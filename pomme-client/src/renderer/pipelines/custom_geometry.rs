//! Entity geometry built per frame rather than from a model, as vanilla's
//! `submitCustomGeometry` callers emit it: paintings (`PaintingRenderer`,
//! `entitySolidZOffsetForward` on the paintings atlas), experience orbs
//! (`ExperienceOrbRenderer`, `entityTranslucent`), a burning entity's
//! flames (`FlameFeatureRenderer`, `entityCutoutCull` on the blocks atlas),
//! the end portal's and gateway's faces (`AbstractEndPortalRenderer`), the
//! gateway's beam (`BeaconRenderer.submitBeaconBeam`) and a lead
//! (`LeashFeatureRenderer`, which takes no diffuse light: its quads have no
//! normal). The end portal shader also fills the win screen
//! (`WinScreen.extractBackground`).
//! Each vertex carries its own light, since a painting samples one per block
//! it covers.

use std::collections::HashMap;

use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::atlas::TextureAtlas;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{rhi, shader, util};
use crate::resources::{ResourceManager, resource_id};

/// The textures the geometry samples. Paintings key theirs by sprite id
/// (`minecraft:kebab`), as `AtlasIds.PAINTINGS` does.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CustomTexture {
    Painting(String),
    /// `PaintingRenderer.BACK_SPRITE_LOCATION`.
    PaintingBack,
    /// `ExperienceOrbRenderer.EXPERIENCE_ORB_LOCATION`.
    ExperienceOrb,
    /// `DragonFireballRenderer.TEXTURE_LOCATION`.
    DragonFireball,
    /// The paintings atlas's missing sprite, for a variant with no texture.
    Missing,
    /// The blocks atlas, animated in place.
    BlockAtlas,
    /// `AbstractEndPortalRenderer.END_SKY_LOCATION`, the portals' `Sampler0`;
    /// their `Sampler1` is always `END_PORTAL_LOCATION`.
    EndSky,
    /// `TheEndGatewayRenderer.BEAM_LOCATION`.
    EndGatewayBeam,
    /// `BeaconRenderer.BEAM_LOCATION`.
    BeaconBeam,
    /// `EnderDragonRenderer.CRYSTAL_BEAM_LOCATION`.
    EndCrystalBeam,
    /// `GuardianRenderer.GUARDIAN_BEAM_LOCATION`.
    GuardianBeam,
    /// A white texel, for geometry with no texture.
    White,
}

/// Which render type a quad draws with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum CustomRender {
    /// `entitySolidZOffsetForward`: a painting sits over its wall.
    Solid,
    /// `entityCutoutCull`.
    Cutout,
    /// `entityCutout` and `RenderTypes.endCrystalBeam`: cut out, both sides.
    CutoutNoCull,
    /// `RenderTypes.endPortal()`.
    EndPortal,
    /// `RenderTypes.endGateway()`.
    EndGateway,
    /// `RenderTypes.beaconBeam(texture, false)`: the beam's solid core.
    BeamOpaque,
    /// `entityTranslucent`, drawn far to near.
    Translucent,
    /// `RenderTypes.beaconBeam(texture, true)`: the beam's glow, drawn far to
    /// near without writing depth.
    BeamTranslucent,
    /// `RenderTypes.lightning()`: the vertex colours added over the scene,
    /// drawn far to near.
    Lightning,
    /// `RenderTypes.debugFilledBox()`: the bare vertex colours of a gizmo's
    /// faces, both sides, blended without writing depth.
    GizmoFill,
}

impl CustomRender {
    const ALL: [Self; 10] = [
        Self::Solid,
        Self::Cutout,
        Self::CutoutNoCull,
        Self::EndPortal,
        Self::EndGateway,
        Self::BeamOpaque,
        Self::Translucent,
        Self::BeamTranslucent,
        Self::Lightning,
        Self::GizmoFill,
    ];

    fn is_portal(self) -> bool {
        matches!(self, Self::EndPortal | Self::EndGateway)
    }

    fn is_beam(self) -> bool {
        matches!(self, Self::BeamOpaque | Self::BeamTranslucent)
    }

    /// `sortOnUpload`.
    fn sorts(self) -> bool {
        matches!(
            self,
            Self::Translucent | Self::BeamTranslucent | Self::Lightning | Self::GizmoFill
        )
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct CustomVertex {
    /// Anchor-relative, like the entity pipelines' model space.
    pub position: [f32; 3],
    pub uv: [f32; 2],
    pub color: [u8; 4],
    /// A set w lights both faces as the front, without PER_FACE_LIGHTING.
    pub normal: [i8; 4],
    /// The light lane (`LightLevels::lane`).
    pub light: f32,
}

impl CustomVertex {
    const BUFFER: rhi::VertexBufferLayout<'static> =
        rhi::vertex_buffer!(Self, [Float32x3, Float32x2, Unorm8x4, Snorm8x4, Float32]);
}

/// One quad, its corners in vanilla's emission order.
#[derive(Clone, Debug, PartialEq)]
pub struct CustomQuad {
    pub texture: CustomTexture,
    pub render: CustomRender,
    pub corners: [CustomVertex; 4],
}

struct LoadedTexture {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
}

struct Run {
    texture: rhi::backend::BindGroup,
    render: CustomRender,
    vertices: std::ops::Range<u32>,
}

pub struct CustomGeometryPipeline {
    /// By `CustomRender`.
    pipelines: [rhi::backend::RenderPipeline; 10],
    pipeline_layout: rhi::backend::PipelineLayout,
    /// The portals': both their textures, and `GameTime` pushed.
    portal_layout: rhi::backend::PipelineLayout,
    /// `WinScreen`'s end portal fill of the whole screen.
    screen_portal: rhi::backend::RenderPipeline,
    camera_layout: rhi::backend::BindGroupLayout,
    tex_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    lightmap_set: rhi::backend::BindGroup,
    sampler: rhi::backend::Sampler,
    /// The portal and beam textures' default sampler
    /// (`AbstractTexture.sampler`).
    repeat_sampler: rhi::backend::Sampler,
    textures: HashMap<CustomTexture, LoadedTexture>,
    /// `END_PORTAL_LOCATION`, bound at set 2 for the portals.
    end_portal: Option<LoadedTexture>,
    /// `Globals.GameTime` for the frame.
    game_time: f32,
    atlas_set: rhi::backend::BindGroup,
    vertices: super::item_entity::FrameArena<CustomVertex>,
    runs: Vec<Run>,
}

impl CustomGeometryPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        atlas: &TextureAtlas,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let tex_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, tex_layout, lightmap.layout],
            None,
        );
        let portal_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, tex_layout, tex_layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::FRAGMENT,
                size: 4,
            }),
        );
        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            std::mem::size_of::<CameraUniform>() as u64,
            "custom_geometry_camera",
        );
        let vertices = super::item_entity::FrameArena::new(
            device,
            rhi::BufferUsages::VERTEX,
            "custom_geometry_vertices".into(),
        );
        let sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let repeat_sampler =
            rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST_REPEAT);
        let mut pipeline = Self {
            pipelines: create_pipelines(device, targets, pipeline_layout, portal_layout),
            pipeline_layout,
            portal_layout,
            screen_portal: create_screen_portal_pipeline(device, targets, portal_layout),
            camera_layout,
            tex_layout,
            camera_sets,
            camera_buffers,
            lightmap_set: lightmap.group,
            sampler,
            repeat_sampler,
            textures: HashMap::new(),
            end_portal: None,
            game_time: 0.0,
            atlas_set: rhi::backend::BindGroup::default(),
            vertices,
            runs: Vec::new(),
        };
        pipeline.reload_textures(device, resources);
        pipeline.rebind_atlas(device, atlas);
        pipeline
    }

    /// The paintings atlas's sources (`atlases/paintings.json`: the
    /// `painting` directory) and the orb and dragon fireball textures.
    pub fn reload_textures(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        self.destroy_textures(device);
        // The orb's texture moved into `experience/` after 1.21.11.
        let mut sources = vec![
            (
                CustomTexture::ExperienceOrb,
                vec![
                    resource_id!("minecraft:textures/entity/experience/experience_orb.png"),
                    resource_id!("minecraft:textures/entity/experience_orb.png"),
                ],
            ),
            (
                CustomTexture::DragonFireball,
                vec![resource_id!(
                    "minecraft:textures/entity/enderdragon/dragon_fireball.png"
                )],
            ),
        ];
        match resources.list_resources("textures/painting", &|id| id.path().ends_with(".png")) {
            Ok(entries) => sources.extend(entries.into_keys().filter_map(|id| {
                let name = id
                    .path()
                    .strip_prefix("textures/painting/")?
                    .strip_suffix(".png")?;
                let texture = if id.namespace() == "minecraft" && name == "back" {
                    CustomTexture::PaintingBack
                } else {
                    CustomTexture::Painting(format!("{}:{name}", id.namespace()))
                };
                Some((texture, vec![id]))
            })),
            Err(error) => tracing::warn!("Failed to list painting textures: {error}"),
        }
        for (key, ids) in sources {
            let texture = super::entity_renderer::load_entity_texture(device, resources, &ids, 16);
            self.insert_texture(device, key, texture);
        }
        let (pixels, size) = crate::ui::object_glyph::missing_tile();
        let missing = util::create_sampled_texture(device, "missing", &pixels, size, size);
        self.insert_texture(device, CustomTexture::Missing, missing);
        let white = util::create_sampled_texture(device, "white", &[255; 4], 1, 1);
        self.insert_texture(device, CustomTexture::White, white);
        let repeating = |id| {
            let texture = super::entity_renderer::load_entity_texture(device, resources, &[id], 16);
            self.loaded(device, texture, self.repeat_sampler)
        };
        let end_sky = repeating(resource_id!("minecraft:textures/environment/end_sky.png"));
        let end_portal = repeating(resource_id!(
            "minecraft:textures/entity/end_portal/end_portal.png"
        ));
        let beam = repeating(resource_id!(
            "minecraft:textures/entity/end_portal/end_gateway_beam.png"
        ));
        let crystal_beam = repeating(resource_id!(
            "minecraft:textures/entity/end_crystal/end_crystal_beam.png"
        ));
        let guardian_beam = repeating(resource_id!(
            "minecraft:textures/entity/guardian/guardian_beam.png"
        ));
        let beacon_beam = repeating(resource_id!(
            "minecraft:textures/entity/beacon/beacon_beam.png"
        ));
        self.textures.insert(CustomTexture::EndSky, end_sky);
        self.textures.insert(CustomTexture::BeaconBeam, beacon_beam);
        self.textures.insert(CustomTexture::EndGatewayBeam, beam);
        self.textures
            .insert(CustomTexture::EndCrystalBeam, crystal_beam);
        self.textures
            .insert(CustomTexture::GuardianBeam, guardian_beam);
        self.end_portal = Some(end_portal);
    }

    fn insert_texture(
        &mut self,
        device: &rhi::backend::Device,
        key: CustomTexture,
        texture: rhi::backend::Texture,
    ) {
        let loaded = self.loaded(device, texture, self.sampler);
        self.textures.insert(key, loaded);
    }

    fn loaded(
        &self,
        device: &rhi::backend::Device,
        texture: rhi::backend::Texture,
        sampler: rhi::backend::Sampler,
    ) -> LoadedTexture {
        let set = util::create_texture_group(device, self.tex_layout, texture.handle(), sampler);
        LoadedTexture { texture, set }
    }

    fn destroy_textures(&mut self, device: &rhi::backend::Device) {
        for loaded in self
            .textures
            .drain()
            .map(|(_, loaded)| loaded)
            .chain(self.end_portal.take())
        {
            loaded.set.destroy(device);
            loaded.texture.destroy(device);
        }
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.atlas_set.replace(
            device,
            self.tex_layout,
            &util::texture_binding(atlas.texture.handle(), self.sampler),
        );
    }

    fn texture_set(&self, texture: &CustomTexture) -> Option<rhi::backend::BindGroup> {
        match texture {
            CustomTexture::BlockAtlas => Some(self.atlas_set),
            _ => self.textures.get(texture).map(|loaded| loaded.set),
        }
    }

    pub fn has_texture(&self, texture: &CustomTexture) -> bool {
        self.texture_set(texture).is_some()
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        self.camera_buffers[frame].write(bytemuck::bytes_of(uniform));
    }

    /// Uploads `quads` by render type, the sorted ones far to near from the
    /// camera, as `sortOnUpload` orders them. `game_time` is
    /// `Globals.GameTime`, which the portals scroll by.
    pub fn prepare(
        &mut self,
        device: &rhi::backend::Device,
        frame: usize,
        camera: glam::Vec3,
        quads: &[CustomQuad],
        game_time: f32,
    ) {
        self.runs.clear();
        self.game_time = game_time;
        let center = |quad: &CustomQuad| {
            quad.corners
                .iter()
                .map(|v| glam::Vec3::from(v.position))
                .sum::<glam::Vec3>()
                / 4.0
        };
        let mut order: Vec<&CustomQuad> = quads
            .iter()
            .filter(|quad| self.has_texture(&quad.texture))
            .collect();
        order.sort_by(|a, b| {
            a.render.cmp(&b.render).then_with(|| {
                if a.render.sorts() {
                    let distance = |q| center(q).distance_squared(camera);
                    distance(b).total_cmp(&distance(a))
                } else {
                    a.texture.cmp(&b.texture)
                }
            })
        });
        let mut vertices = Vec::with_capacity(order.len() * 6);
        for quad in order {
            let start = vertices.len() as u32;
            for i in [0, 1, 2, 0, 2, 3] {
                vertices.push(quad.corners[i]);
            }
            let Some(texture) = self.texture_set(&quad.texture) else {
                continue;
            };
            match self.runs.last_mut() {
                Some(run) if run.texture == texture && run.render == quad.render => {
                    run.vertices.end = vertices.len() as u32;
                }
                _ => self.runs.push(Run {
                    texture,
                    render: quad.render,
                    vertices: start..vertices.len() as u32,
                }),
            }
        }
        self.vertices.begin_frame(device, frame, vertices.len());
        self.vertices.push(frame, &vertices);
    }

    pub fn draw(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        if self.runs.is_empty() {
            return;
        }
        pass.set_vertex_buffer(0, self.vertices.buffer(frame).handle());
        let mut bound = None;
        for run in &self.runs {
            if bound != Some(run.render) {
                pass.set_pipeline(&self.pipelines[run.render as usize]);
                // Bound after the pipeline, whose layout they're checked
                // against.
                pass.set_bind_group(0, self.camera_sets[frame]);
                if run.render.is_portal() {
                    let Some(end_portal) = &self.end_portal else {
                        continue;
                    };
                    pass.set_bind_group(2, end_portal.set);
                    pass.set_push_constants(
                        rhi::ShaderStages::FRAGMENT,
                        0,
                        bytemuck::bytes_of(&self.game_time),
                    );
                } else {
                    pass.set_bind_group(2, self.lightmap_set);
                }
                bound = Some(run.render);
            }
            pass.set_bind_group(1, run.texture);
            pass.draw(
                run.vertices.end - run.vertices.start,
                1,
                run.vertices.start,
                0,
            );
        }
    }

    /// Vanilla `WinScreen.extractBackground` under the poem: the end portal
    /// over the whole screen, at the world frame's `GameTime`.
    pub fn draw_screen_portal(&self, pass: &mut rhi::backend::RenderPassEncoder) {
        let (Some(end_sky), Some(end_portal)) =
            (self.textures.get(&CustomTexture::EndSky), &self.end_portal)
        else {
            return;
        };
        pass.set_pipeline(&self.screen_portal);
        pass.set_bind_group(1, end_sky.set);
        pass.set_bind_group(2, end_portal.set);
        pass.set_push_constants(
            rhi::ShaderStages::FRAGMENT,
            0,
            bytemuck::bytes_of(&self.game_time),
        );
        pass.draw(3, 1, 0, 0);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        std::mem::replace(
            &mut self.screen_portal,
            create_screen_portal_pipeline(device, targets, self.portal_layout),
        )
        .destroy(device);
        for pipeline in std::mem::replace(
            &mut self.pipelines,
            create_pipelines(device, targets, self.pipeline_layout, self.portal_layout),
        ) {
            pipeline.destroy(device);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.destroy_textures(device);
        util::destroy_buffers(device, &mut self.camera_buffers);
        self.vertices.destroy(device);
        self.sampler.destroy(device);
        self.repeat_sampler.destroy(device);
        self.atlas_set.destroy(device);
        for pipeline in std::mem::take(&mut self.pipelines) {
            pipeline.destroy(device);
        }
        std::mem::take(&mut self.screen_portal).destroy(device);
        self.pipeline_layout.destroy(device);
        self.portal_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.camera_layout.destroy(device);
        self.tex_layout.destroy(device);
    }
}

fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    portal_layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 10] {
    CustomRender::ALL.map(|render| {
        if render == CustomRender::Lightning {
            create_lightning_pipeline(device, targets, layout)
        } else if render == CustomRender::GizmoFill {
            create_gizmo_fill_pipeline(device, targets, layout)
        } else if render.is_portal() {
            create_portal_pipeline(device, targets, portal_layout, render)
        } else if render.is_beam() {
            create_beam_pipeline(device, targets, layout, render)
        } else {
            create_pipeline(device, targets, layout, render)
        }
    })
}

/// `RenderPipelines.LIGHTNING`.
fn create_lightning_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::WRITE),
            blend: Some(rhi::BlendState::LIGHTNING),
            cull_mode: rhi::CullMode::Back,
            ..rhi::RenderPipelineDesc::new(
                "lightning",
                shader::include_shader!("custom_geometry.vert"),
                shader::include_shader!("lightning.frag"),
                &[CustomVertex::BUFFER],
            )
        },
    )
}

/// `RenderPipelines.DEBUG_FILLED_BOX`.
fn create_gizmo_fill_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::READ_ONLY),
            blend: Some(rhi::BlendState::TRANSLUCENT),
            cull_mode: rhi::CullMode::None,
            ..rhi::RenderPipelineDesc::new(
                "gizmo_fill",
                shader::include_shader!("custom_geometry.vert"),
                shader::include_shader!("gizmo_fill.frag"),
                &[CustomVertex::BUFFER],
            )
        },
    )
}

/// `RenderPipelines.BEACON_BEAM_OPAQUE` and `BEACON_BEAM_TRANSLUCENT`: culled,
/// the glow blended over without writing depth.
fn create_beam_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    render: CustomRender,
) -> rhi::backend::RenderPipeline {
    let translucent = render == CustomRender::BeamTranslucent;
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(if translucent {
                rhi::DepthState::READ_ONLY
            } else {
                rhi::DepthState::WRITE
            }),
            blend: translucent.then_some(rhi::BlendState::TRANSLUCENT),
            cull_mode: rhi::CullMode::Back,
            ..rhi::RenderPipelineDesc::new(
                "beacon_beam",
                shader::include_shader!("beacon_beam.vert"),
                shader::include_shader!("beacon_beam.frag"),
                &[CustomVertex::BUFFER],
            )
        },
    )
}

/// The end portal pipeline drawn over the GUI: no depth, no vertex input.
fn create_screen_portal_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc::new(
            "end_portal_screen",
            shader::include_shader!("end_portal_screen.vert"),
            shader::include_shader!("end_portal.frag"),
            &[],
        ),
    )
}

/// `RenderPipelines.END_PORTAL_SNIPPET`: culled, depth tested and written.
fn create_portal_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    render: CustomRender,
) -> rhi::backend::RenderPipeline {
    let fragment = if render == CustomRender::EndPortal {
        shader::include_shader!("end_portal.frag")
    } else {
        shader::include_shader!("end_gateway.frag")
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState::WRITE),
            cull_mode: rhi::CullMode::Back,
            ..rhi::RenderPipelineDesc::new(
                "end_portal",
                shader::include_shader!("end_portal.vert"),
                fragment,
                &[CustomVertex::BUFFER],
            )
        },
    )
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    render: CustomRender,
) -> rhi::backend::RenderPipeline {
    let translucent = render == CustomRender::Translucent;
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            depth: Some(rhi::DepthState {
                // `VIEW_OFFSET_Z_LAYERING_FORWARD`: a painting's front sits
                // over the wall behind it.
                bias: (render == CustomRender::Solid).then_some(rhi::DepthBias {
                    constant: -1,
                    slope: -1.0,
                }),
                ..rhi::DepthState::WRITE
            }),
            blend: translucent.then_some(rhi::BlendState::TRANSLUCENT),
            // Paintings and flames cull their back faces; an orb's quad faces
            // the camera, and the no-cull cutouts show both sides.
            cull_mode: if translucent || render == CustomRender::CutoutNoCull {
                rhi::CullMode::None
            } else {
                rhi::CullMode::Back
            },
            ..rhi::RenderPipelineDesc::new(
                "custom_geometry",
                shader::include_shader!("custom_geometry.vert"),
                shader::include_shader!("custom_geometry.frag"),
                &[CustomVertex::BUFFER],
            )
        },
    )
}
