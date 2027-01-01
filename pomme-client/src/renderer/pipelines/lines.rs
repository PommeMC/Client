//! Vanilla `rendertype_lines`: each line a screen-space quad `LineWidth`
//! pixels wide, drawn as one instance of six vertices.

use crate::physics::block_shape::{LocalBox, outline_edges};
use crate::renderer::camera::CameraUniform;
use crate::renderer::{rhi, shader, util};

/// `POSITION_COLOR_NORMAL_LINE_WIDTH`, one per line: its ends, anchor-relative,
/// whose difference is vanilla's `Normal`.
#[repr(C)]
#[derive(Copy, Clone, Debug, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Line {
    start: [f32; 3],
    end: [f32; 3],
    /// RGBA.
    color: [u8; 4],
    width: f32,
}

impl Line {
    const BUFFER: rhi::VertexBufferLayout<'static> = rhi::VertexBufferLayout {
        stride: size_of::<Self>() as u32,
        step_mode: rhi::VertexStepMode::Instance,
        attributes: &rhi::packed_attributes(
            0,
            [
                rhi::VertexFormat::Float32x3,
                rhi::VertexFormat::Float32x3,
                rhi::VertexFormat::Unorm8x4,
                rhi::VertexFormat::Float32,
            ],
        ),
    };

    /// A line from `start` to `end` in an ARGB `color`.
    pub fn new(start: glam::Vec3, end: glam::Vec3, color: u32, width: f32) -> Self {
        let [a, r, g, b] = color.to_be_bytes();
        Self {
            start: start.to_array(),
            end: end.to_array(),
            color: [r, g, b, a],
            width,
        }
    }

    #[cfg(test)]
    pub fn start(&self) -> [f32; 3] {
        self.start
    }

    #[cfg(test)]
    pub fn end(&self) -> [f32; 3] {
        self.end
    }
}

#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct LinePush {
    screen_size: [f32; 2],
    /// Whether `Normal` is the line's unit direction, as `ShapeRenderer`
    /// writes it, rather than its full length, as gizmos do.
    unit_normal: f32,
    _pad: f32,
}

/// `ARGB.black(102)`, the block outline without high contrast.
const OUTLINE_COLOR: u32 = 0x6600_0000;

/// Which vanilla pipeline the lines draw through.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum LineKind {
    /// `RenderPipelines.LINES_TRANSLUCENT`, the block outline's.
    Translucent,
    /// `RenderPipelines.LINES`, opaque gizmos'.
    Opaque,
    /// `RenderPipelines.LINES_TRANSLUCENT_NO_DEPTH_WRITE`, translucent gizmos'.
    TranslucentNoDepthWrite,
}

pub struct LinePipeline {
    kind: LineKind,
    pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// Per frame, grown to fit the most lines a frame has drawn.
    instance_buffers: Vec<rhi::backend::Buffer>,
}

impl LinePipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        kind: LineKind,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX,
                size: size_of::<LinePush>() as u32,
            }),
        );
        let pipeline = create_pipeline(device, targets, pipeline_layout, kind);
        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "lines_camera",
        );
        let instance_buffers = util::create_per_frame_host_buffers(
            device,
            (64 * size_of::<Line>()) as u64,
            rhi::BufferUsages::VERTEX,
            "lines_instances",
        );
        Self {
            kind,
            pipeline,
            pipeline_layout,
            camera_layout,
            camera_sets,
            camera_buffers,
            instance_buffers,
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        self.camera_buffers[frame].write(bytemuck::bytes_of(uniform));
    }

    /// `LevelRenderer.submitBlockOutline`: `boxes`' outline at `origin`
    /// (anchor-relative), `Window.getAppropriateLineWidth` wide.
    pub fn draw_outline(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        boxes: &[LocalBox],
        origin: glam::Vec3,
        screen_size: [f32; 2],
    ) {
        let width = (screen_size[0] / 1920.0 * 2.5).max(2.5);
        let lines: Vec<Line> = outline_edges(boxes)
            .into_iter()
            .map(|(start, end)| {
                let start = origin + glam::DVec3::from(start).as_vec3();
                let end = origin + glam::DVec3::from(end).as_vec3();
                Line::new(start, end, OUTLINE_COLOR, width)
            })
            .collect();
        self.draw(device, pass, frame, &lines, screen_size);
    }

    pub fn draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        lines: &[Line],
        screen_size: [f32; 2],
    ) {
        if lines.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(lines);
        if bytes.len() as u64 > self.instance_buffers[frame].size() {
            let grown = rhi::backend::Buffer::new(
                device,
                "lines_instances",
                (bytes.len() as u64).next_power_of_two(),
                rhi::BufferUsages::VERTEX,
                rhi::MemoryLocation::Host,
            );
            std::mem::replace(&mut self.instance_buffers[frame], grown).destroy(device);
        }
        self.instance_buffers[frame].write(bytes);
        let push = LinePush {
            screen_size,
            unit_normal: if self.kind == LineKind::Translucent {
                1.0
            } else {
                0.0
            },
            _pad: 0.0,
        };
        pass.set_pipeline(&self.pipeline);
        pass.set_push_constants(rhi::ShaderStages::VERTEX, 0, bytemuck::bytes_of(&push));
        pass.set_bind_groups(0, &[self.camera_sets[frame]]);
        pass.set_vertex_buffer(0, self.instance_buffers[frame].handle());
        pass.draw(6, lines.len() as u32, 0, 0);
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = create_pipeline(device, targets, self.pipeline_layout, self.kind);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.instance_buffers);
        self.pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.camera_layout.destroy(device);
    }
}

fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    kind: LineKind,
) -> rhi::backend::RenderPipeline {
    let translucent = Some(rhi::BlendState::TRANSLUCENT);
    let (label, blend, depth) = match kind {
        LineKind::Translucent => ("lines translucent", translucent, rhi::DepthState::WRITE),
        LineKind::Opaque => ("lines", None, rhi::DepthState::WRITE),
        LineKind::TranslucentNoDepthWrite => (
            "lines translucent no depth write",
            translucent,
            rhi::DepthState::READ_ONLY,
        ),
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode: rhi::CullMode::None,
            depth: Some(depth),
            blend,
            ..rhi::RenderPipelineDesc::new(
                label,
                shader::include_shader!("lines.vert"),
                shader::include_shader!("lines.frag"),
                &[Line::BUFFER],
            )
        },
    )
}
