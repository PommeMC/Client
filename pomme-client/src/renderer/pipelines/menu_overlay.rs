use std::collections::HashMap;
use std::io::{self, Read};
use std::time::{SystemTime, UNIX_EPOCH};

use pomme_protocol::map::DECORATION_TYPES;

use crate::assets::load_resource_image;
use crate::player::default_skin;
use crate::renderer::pipelines::block_entity::{BANNER_PATTERN_DIR, entity_texture_ids};
use crate::renderer::{MAX_FRAMES_IN_FLIGHT, packing, rhi, shader, util};
use crate::resources::pack_resources::{POMME_ICON, POMME_ICONS_FONT, POMME_UI_FONT};
use crate::resources::{ResourceError, ResourceId, ResourceManager, resource_id};
use crate::ui::font::{FontSources, GLYPH_ATLAS_SIZE, GlyphInfo, GlyphMap};
use crate::ui::text::{InlineObject, PREFIX_CODE, TextSpan, font_spans};
use crate::world::block::item_model::ItemHolder;
use crate::world::block::model::TextureId;
use crate::world::map_data::MAP_SIZE;

const ATLAS_SIZE: u32 = 512;
const RASTER_PX: f32 = 48.0;
const UNDERWATER_TEXTURE: ResourceId = resource_id!("minecraft:textures/misc/underwater.png");
/// Pages the glyph atlas arrays start with, 1 MiB per array: enough for Latin,
/// obfuscated and a few thousand CJK glyphs without growing.
const INITIAL_GRAYSCALE_FONT_LAYERS: u32 = 16;
const INITIAL_COLORED_FONT_LAYERS: u32 = 4;

/// menu_overlay.frag's texture slots: slot `n` binds its texture at `n` and
/// its sampler at `TEXTURE_SLOTS + n`.
const TEXTURE_SLOTS: u32 = 10;
const TEXTURES: &[rhi::BindGroupLayoutEntry] = &{
    let stage = rhi::ShaderStages::FRAGMENT;
    let mut entries = [rhi::BindGroupLayoutEntry::texture(stage); 2 * TEXTURE_SLOTS as usize];
    let mut i = TEXTURE_SLOTS as usize;
    while i < entries.len() {
        entries[i] = rhi::BindGroupLayoutEntry::sampler(stage);
        i += 1;
    }
    entries
};

/// The bindings pointing texture slot `slot` at `texture`, sampled with
/// `sampler`.
fn slot_bindings(
    slot: u32,
    texture: rhi::backend::TextureHandle,
    sampler: rhi::backend::Sampler,
) -> [(u32, rhi::backend::BindingResource); 2] {
    [
        (slot, rhi::backend::BindingResource::Texture(texture)),
        (
            TEXTURE_SLOTS + slot,
            rhi::backend::BindingResource::Sampler(sampler),
        ),
    ]
}

/// Each [`TEXTURES`] slot's texture and sampler.
type TextureSlots = [(rhi::backend::TextureHandle, rhi::backend::Sampler); TEXTURE_SLOTS as usize];

/// The [`TEXTURES`] bindings pointing every slot at its texture.
fn texture_slot_bindings(slots: &TextureSlots) -> Vec<(u32, rhi::backend::BindingResource)> {
    (0..)
        .zip(slots)
        .flat_map(|(slot, &(texture, sampler))| slot_bindings(slot, texture, sampler))
        .collect()
}

pub const ICON_USER: char = '\u{f007}';
pub const ICON_LINK: char = '\u{f0c1}';
pub const ICON_PAINTBRUSH: char = '\u{f1fc}';
pub const ICON_GEAR: char = '\u{f013}';
pub const ICON_GLOBE: char = '\u{f0ac}';
pub const ICON_COMMENT: char = '\u{f075}';
pub const ICON_CODE: char = '\u{f121}';
pub const ICON_CHECK: char = '\u{f00c}';
pub const ICON_USERS: char = '\u{f0c0}';
pub const ICON_LANGUAGE: char = '\u{f1ab}';
pub const ICON_UNIVERSAL_ACCESS: char = '\u{f29a}';
pub const ICON_DOWNLOAD: char = '\u{f019}';
pub const ICON_RETRY: char = '\u{f2f9}';

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    uv: [f32; 2],
    color: [f32; 4],
    mode: f32,
    rect_size: [f32; 2],
    corner_radius: f32,
}

const INITIAL_VERTICES: usize = 16384;
const VERTEX_SIZE: usize = size_of::<Vertex>();

/// One frame slot's vertex buffer. It grows by replacing the buffer; the old
/// one may still be read by draws recorded earlier, so it is only freed once
/// the slot comes round again.
struct VertexSlot {
    buffer: rhi::backend::Buffer,
    capacity: usize,
    retired: Vec<rhi::backend::Buffer>,
}

impl VertexSlot {
    fn new(device: &rhi::backend::Device, capacity: usize) -> Self {
        let buffer = rhi::backend::Buffer::new(
            device,
            "menu_vertices",
            (capacity * VERTEX_SIZE) as u64,
            rhi::BufferUsages::VERTEX,
            rhi::MemoryLocation::Host,
        );
        Self {
            buffer,
            capacity,
            retired: Vec::new(),
        }
    }

    fn free_retired(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.retired);
    }

    fn destroy(mut self, device: &rhi::backend::Device) {
        self.free_retired(device);
        self.buffer.destroy(device);
    }
}

/// One frame slot's host buffer for glyph uploads. Unlike [`VertexSlot`] it
/// frees a replaced buffer at once: the slot's fence has passed, and a frame
/// uploads glyphs only once.
#[derive(Default)]
struct GlyphStaging {
    buffer: Option<rhi::backend::Buffer>,
}

impl GlyphStaging {
    /// Copies `bytes` to the start of the buffer, growing it to fit.
    fn fill(
        &mut self,
        device: &rhi::backend::Device,
        bytes: &[u8],
    ) -> Result<rhi::backend::BufferHandle, String> {
        let size = bytes.len() as u64;
        let buffer = match &mut self.buffer {
            Some(buffer) if buffer.size() >= size => buffer,
            slot => {
                let grown = rhi::backend::Buffer::try_new(
                    device,
                    "mc_font_staging",
                    size.next_power_of_two(),
                    rhi::BufferUsages::COPY_SRC,
                    rhi::MemoryLocation::Host,
                )?;
                if let Some(old) = slot.take() {
                    old.destroy(device);
                }
                slot.insert(grown)
            }
        };
        buffer.write(bytes);
        Ok(buffer.handle())
    }

    fn destroy(self, device: &rhi::backend::Device) {
        if let Some(buffer) = self.buffer {
            buffer.destroy(device);
        }
    }
}

/// The blend a batch draws with, each its own pipeline over the same
/// shaders.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayBlend {
    Over,
    /// Vanilla `RenderPipelines.CROSSHAIR`.
    Invert,
    /// Vanilla `RenderPipelines.VIGNETTE`.
    Vignette,
}

impl OverlayBlend {
    const ALL: [Self; 3] = [Self::Over, Self::Invert, Self::Vignette];

    fn of(elem: &MenuElement) -> Self {
        match elem {
            MenuElement::ImageInvert { .. } => Self::Invert,
            MenuElement::Vignette { .. } | MenuElement::CreditsVignette { .. } => Self::Vignette,
            _ => Self::Over,
        }
    }

    fn state(self) -> rhi::BlendState {
        match self {
            Self::Over => rhi::BlendState::TRANSLUCENT_PREMULTIPLIED_ALPHA,
            // Transparent texels output rgb 0 / alpha 0, so the blend's
            // ONE_MINUS_SRC_COLOR keeps dst.
            Self::Invert => rhi::BlendState::INVERT,
            Self::Vignette => rhi::BlendState::VIGNETTE,
        }
    }
}

struct DrawOp {
    start: u32,
    count: u32,
    scissor: Option<[f32; 4]>,
    blend: OverlayBlend,
}

/// Ends the current batch (if non-empty) as a `DrawOp` and starts the next
/// one at `end`.
fn flush_draw_op(
    draw_ops: &mut Vec<DrawOp>,
    cmd_start: &mut u32,
    end: u32,
    scissor: Option<[f32; 4]>,
    blend: OverlayBlend,
) {
    if end > *cmd_start {
        draw_ops.push(DrawOp {
            start: *cmd_start,
            count: end - *cmd_start,
            scissor,
            blend,
        });
    }
    *cmd_start = end;
}

struct GlyphEntry {
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    width_px: f32,
    height_px: f32,
    /// Text layout at `RASTER_PX`: pen advance, and the bitmap's offset from
    /// the pen and from the line's top.
    advance_px: f32,
    left_px: f32,
    top_px: f32,
}

struct FontAtlas {
    glyphs: HashMap<char, GlyphEntry>,
}

/// Both selected UI fonts, decoded and rasterized before live activation.
pub(crate) struct PreparedFontAtlas {
    atlas: FontAtlas,
    image: AtlasImage,
}

impl PreparedFontAtlas {
    pub(crate) fn prepare(resources: &dyn ResourceManager) -> Result<Self, String> {
        let (atlas, image) = build_font_atlas(resources)?;
        Ok(Self { atlas, image })
    }
}

fn build_font_atlas(resources: &dyn ResourceManager) -> Result<(FontAtlas, AtlasImage), String> {
    let load_font = |id: &ResourceId| {
        let resource = resources
            .get_resource(id)
            .map_err(|error| format!("failed to resolve UI font {id}: {error}"))?
            .ok_or_else(|| format!("missing UI font {id}"))?;
        let content = resource.content();
        let mut bytes = Vec::new();
        content
            .open()
            .map_err(|error| error.to_string())?
            .read_to_end(&mut bytes)
            .map_err(|source| {
                ResourceError::Io {
                    operation: "read UI font",
                    id: Some(id.clone()),
                    origin: content.origin().clone(),
                    source,
                }
                .to_string()
            })?;
        fontdue::Font::from_bytes(bytes, fontdue::FontSettings::default()).map_err(|error| {
            format!(
                "failed to parse UI font {id} from {:?}: {error}",
                content.origin()
            )
        })
    };
    let font = load_font(&POMME_UI_FONT)?;
    let icon_font = load_font(&POMME_ICONS_FONT)?;

    let mut glyphs = HashMap::new();
    let mut pixels = vec![0u8; (ATLAS_SIZE * ATLAS_SIZE * 4) as usize];
    let mut cursor_x = 0u32;
    let mut cursor_y = 0u32;
    let mut row_height = 0u32;

    let ascent = font
        .horizontal_line_metrics(RASTER_PX)
        .map_or(RASTER_PX, |m| m.ascent);
    let text_chars: Vec<(char, &fontdue::Font)> = (' '..='~').map(|ch| (ch, &font)).collect();
    let icon_chars: Vec<(char, &fontdue::Font)> = [
        ICON_USER,
        ICON_LINK,
        ICON_PAINTBRUSH,
        ICON_GEAR,
        ICON_GLOBE,
        ICON_COMMENT,
        ICON_CODE,
        ICON_CHECK,
        ICON_USERS,
        ICON_LANGUAGE,
        ICON_UNIVERSAL_ACCESS,
        ICON_DOWNLOAD,
        ICON_RETRY,
    ]
    .iter()
    .map(|&ch| (ch, &icon_font))
    .collect();

    for (ch, raster_font) in text_chars.iter().chain(icon_chars.iter()) {
        let (metrics, bitmap) = raster_font.rasterize(*ch, RASTER_PX);

        if cursor_x + metrics.width as u32 + 1 > ATLAS_SIZE {
            cursor_x = 0;
            cursor_y += row_height + 1;
            row_height = 0;
        }

        if cursor_y + metrics.height as u32 + 1 > ATLAS_SIZE {
            break;
        }

        for row in 0..metrics.height {
            for col in 0..metrics.width {
                let src = row * metrics.width + col;
                let dst_x = cursor_x + col as u32;
                let dst_y = cursor_y + row as u32;
                let dst = ((dst_y * ATLAS_SIZE + dst_x) * 4) as usize;
                let a = bitmap[src];
                pixels[dst] = 255;
                pixels[dst + 1] = 255;
                pixels[dst + 2] = 255;
                pixels[dst + 3] = a;
            }
        }

        let inv = 1.0 / ATLAS_SIZE as f32;
        glyphs.insert(
            *ch,
            GlyphEntry {
                u0: cursor_x as f32 * inv,
                v0: cursor_y as f32 * inv,
                u1: (cursor_x + metrics.width as u32) as f32 * inv,
                v1: (cursor_y + metrics.height as u32) as f32 * inv,
                width_px: metrics.width as f32,
                height_px: metrics.height as f32,
                advance_px: metrics.advance_width,
                left_px: metrics.xmin as f32,
                top_px: ascent - (metrics.ymin + metrics.height as i32) as f32,
            },
        );

        row_height = row_height.max(metrics.height as u32);
        cursor_x += metrics.width as u32 + 1;
    }

    Ok((
        FontAtlas { glyphs },
        AtlasImage {
            pixels,
            width: ATLAS_SIZE,
            height: ATLAS_SIZE,
        },
    ))
}

/// Extract an 8x8 RGBA player face (front face at (8,8) with the hat layer at
/// (40,8) composited over it) from a wide player skin. `None` if the skin is
/// too small. Shared by the Steve-head sprite and live friend faces.
pub(crate) fn extract_face_8x8(rgba: &[u8], sw: u32, sh: u32) -> Option<Vec<u8>> {
    extract_face_8x8_with_hat(rgba, sw, sh, true)
}

pub(crate) fn extract_face_8x8_with_hat(
    rgba: &[u8],
    sw: u32,
    sh: u32,
    hat: bool,
) -> Option<Vec<u8>> {
    // Skins are 64x64 (or 64x32 legacy); both have the face/hat in the
    // top-left.
    if sw < 48 || sh < 16 {
        return None;
    }
    let mut out = vec![0u8; 8 * 8 * 4];
    for y in 0..8u32 {
        for x in 0..8u32 {
            let face_off = (((8 + y) * sw + (8 + x)) * 4) as usize;
            let dst = ((y * 8 + x) * 4) as usize;
            out[dst..dst + 4].copy_from_slice(&rgba[face_off..face_off + 4]);
            if hat {
                // Composite hat over face (ignore fully transparent hat
                // pixels).
                let hat_off = (((8 + y) * sw + (40 + x)) * 4) as usize;
                let ha = rgba[hat_off + 3];
                if ha > 0 {
                    let a = ha as f32 / 255.0;
                    for c in 0..3 {
                        let fg = rgba[hat_off + c] as f32;
                        let bg = out[dst + c] as f32;
                        out[dst + c] = (fg * a + bg * (1.0 - a)) as u8;
                    }
                    out[dst + 3] = out[dst + 3].max(ha);
                }
            }
        }
    }
    Some(out)
}

/// RGBA8 pixels and their size.
struct AtlasImage {
    pixels: Vec<u8>,
    width: u32,
    height: u32,
}

/// The pixel data [`MenuGeometry::new`] produces for the GPU side to upload.
struct MenuAtlases {
    font: AtlasImage,
    sprites: AtlasImage,
    camera_overlay: AtlasImage,
}

/// One frame's menu vertices and the draw batches over them.
pub(crate) struct MenuMesh {
    vertices: Vec<Vertex>,
    ops: Vec<DrawOp>,
}

/// The CPU side of the menu overlay: atlas layouts, text and sprite
/// measurement, and vertex building.
pub struct MenuGeometry {
    atlas: FontAtlas,
    sprite_atlas: SpriteAtlas,
    mc_glyph_map: Option<GlyphMap>,
    obfuscation_rng: ObfuscationRng,
    favicon_regions: std::collections::HashMap<String, [f32; 4]>,
    map_regions: HashMap<i32, [f32; 4]>,
    /// Inline objects drawn since the app last drained them, so the next
    /// frame's atlas holds what the text actually asked for.
    drawn_inline_objects: std::collections::HashMap<String, InlineObject>,
    overlay_uvs: OverlayUvs,
}

impl MenuGeometry {
    fn new(
        font_sources: FontSources<'_>,
        pomme_logo: Option<&image::RgbaImage>,
        font_layer_limit: u32,
    ) -> Result<(Self, MenuAtlases), String> {
        let resources = font_sources.resources;
        let (atlas, font) = build_font_atlas(resources)?;
        let (sprite_atlas, sprites) = build_sprite_atlas(resources, pomme_logo);
        let mc_glyph_map = match GlyphMap::load(font_sources, font_layer_limit) {
            Ok(map) => Some(map),
            Err(error) => {
                tracing::warn!("Minecraft fonts unavailable: {error}");
                None
            }
        };
        let (camera_overlay, overlay_uvs) = build_camera_overlay_texture(resources);

        let obfuscation_seed = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos() as u64;

        let geometry = Self {
            atlas,
            sprite_atlas,
            mc_glyph_map,
            obfuscation_rng: ObfuscationRng::new(obfuscation_seed),
            favicon_regions: std::collections::HashMap::new(),
            map_regions: HashMap::new(),
            drawn_inline_objects: std::collections::HashMap::new(),
            overlay_uvs,
        };
        let atlases = MenuAtlases {
            font,
            sprites,
            camera_overlay,
        };
        Ok((geometry, atlases))
    }

    /// Builds the vertices and draw batches for `elements`.
    fn build(
        &mut self,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> MenuMesh {
        let mut vertices: Vec<Vertex> = Vec::with_capacity(elements.len() * 24);
        // Moved out so the element loop can record into it while `self` is
        // borrowed for the glyph and atlas sources; it keeps its allocation.
        let mut drawn_objects = std::mem::take(&mut self.drawn_inline_objects);
        let mut deferred_tooltips: Vec<&MenuElement> = Vec::new();
        let mut draw_ops: Vec<DrawOp> = Vec::new();
        let mut scissor_stack: Vec<[f32; 4]> = Vec::new();
        let mut cmd_start: u32 = 0;
        let mut cur_blend = OverlayBlend::Over;
        let mut obfuscation_rng = self.obfuscation_rng;

        for elem in elements {
            if matches!(
                elem,
                MenuElement::Tooltip { .. }
                    | MenuElement::TooltipLines { .. }
                    | MenuElement::BundleTooltip { .. }
            ) {
                deferred_tooltips.push(elem);
                continue;
            }
            if matches!(
                elem,
                MenuElement::ScissorPush { .. } | MenuElement::ScissorPop
            ) {
                flush_draw_op(
                    &mut draw_ops,
                    &mut cmd_start,
                    vertices.len() as u32,
                    scissor_stack.last().copied(),
                    cur_blend,
                );
                if let MenuElement::ScissorPush { x, y, w, h } = elem {
                    // Nested regions clip to the intersection with the
                    // enclosing one.
                    let rect = match scissor_stack.last() {
                        Some(outer) => {
                            let x0 = x.max(outer[0]);
                            let y0 = y.max(outer[1]);
                            let x1 = (x + w).min(outer[0] + outer[2]);
                            let y1 = (y + h).min(outer[1] + outer[3]);
                            [x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0)]
                        }
                        None => [*x, *y, *w, *h],
                    };
                    scissor_stack.push(rect);
                } else {
                    scissor_stack.pop();
                }
                continue;
            }
            // An element with another blend needs its own pipeline, so it
            // splits the batch the same way a scissor change does.
            let blend = OverlayBlend::of(elem);
            if blend != cur_blend {
                flush_draw_op(
                    &mut draw_ops,
                    &mut cmd_start,
                    vertices.len() as u32,
                    scissor_stack.last().copied(),
                    cur_blend,
                );
                cur_blend = blend;
            }
            match elem {
                MenuElement::Rect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    color,
                } => {
                    push_rect(&mut vertices, *x, *y, *w, *h, *corner_radius, *color);
                }
                MenuElement::Text {
                    x,
                    y,
                    text,
                    scale,
                    color,
                    centered,
                } => {
                    let start_x = if *centered {
                        *x - self.mc_text_width(text, *scale) / 2.0
                    } else {
                        *x
                    };
                    let span = TextSpan::new(text.clone(), *color);
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        &[span],
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: true,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::TextFlat {
                    x,
                    y,
                    text,
                    scale,
                    color,
                } => {
                    let span = TextSpan::new(text.clone(), *color);
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        &[span],
                        McTextDraw {
                            x: *x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: false,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::TextSpans {
                    x,
                    y,
                    spans,
                    scale,
                    centered,
                } => {
                    let start_x = if *centered {
                        *x - self.spans_width(spans, *scale) / 2.0
                    } else {
                        *x
                    };
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: true,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::Icon {
                    x,
                    y,
                    icon,
                    scale,
                    color,
                } => {
                    push_icon_glyph(&mut vertices, &self.atlas, *x, *y, *icon, *scale, *color);
                }
                MenuElement::Image {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tint,
                }
                | MenuElement::ImageInvert {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        push_textured_quad(&mut vertices, *x, *y, *w, *h, region, *tint, 2.0);
                    }
                }
                MenuElement::SubImage {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    src_rect,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        let u_span = region.u1 - region.u0;
                        let v_span = region.v1 - region.v0;
                        let sub = SpriteRegion {
                            u0: region.u0 + src_rect[0] * u_span,
                            v0: region.v0 + src_rect[1] * v_span,
                            u1: region.u0 + src_rect[2] * u_span,
                            v1: region.v0 + src_rect[3] * v_span,
                            src_w: region.src_w * (src_rect[2] - src_rect[0]),
                            src_h: region.src_h * (src_rect[3] - src_rect[1]),
                            nine_slice_border: 0.0,
                        };
                        push_textured_quad(&mut vertices, *x, *y, *w, *h, &sub, *tint, 2.0);
                    }
                }
                MenuElement::NineSlice {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    border,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        push_nine_slice(&mut vertices, *x, *y, *w, *h, region, *border, *tint);
                    }
                }
                MenuElement::TiledImage {
                    x,
                    y,
                    w,
                    h,
                    sprite,
                    tile_size,
                    tint,
                } => {
                    if let Some(region) = self.sprite_atlas.regions.get(sprite) {
                        let tiles_x = (*w / *tile_size).ceil() as u32;
                        let tiles_y = (*h / *tile_size).ceil() as u32;
                        for ty in 0..tiles_y {
                            for tx in 0..tiles_x {
                                let qx = *x + tx as f32 * *tile_size;
                                let qy = *y + ty as f32 * *tile_size;
                                let qw = (*tile_size).min(*x + *w - qx);
                                let qh = (*tile_size).min(*y + *h - qy);
                                let u_frac = qw / *tile_size;
                                let v_frac = qh / *tile_size;
                                let clipped = SpriteRegion {
                                    u0: region.u0,
                                    v0: region.v0,
                                    u1: region.u0 + (region.u1 - region.u0) * u_frac,
                                    v1: region.v0 + (region.v1 - region.v0) * v_frac,
                                    src_w: region.src_w,
                                    src_h: region.src_h,
                                    nine_slice_border: region.nine_slice_border,
                                };
                                push_textured_quad(
                                    &mut vertices,
                                    qx,
                                    qy,
                                    qw,
                                    qh,
                                    &clipped,
                                    *tint,
                                    2.0,
                                );
                            }
                        }
                    }
                }
                MenuElement::ItemIcon {
                    x,
                    y,
                    w,
                    h,
                    item_name,
                    item_tints,
                    tint,
                    ..
                } => {
                    let atlas_key = item_icon_atlas_key(item_name, item_tints);
                    if let Some(uv) = item_atlas_uvs.get(&atlas_key) {
                        push_quad(
                            &mut vertices,
                            *x,
                            *y,
                            *w,
                            *h,
                            uv[0],
                            uv[1],
                            uv[2],
                            uv[3],
                            *tint,
                            3.0,
                            [0.0, 0.0],
                            0.0,
                        );
                    }
                }
                MenuElement::McText {
                    x,
                    y,
                    spans,
                    scale,
                    centered,
                    shadow,
                } => {
                    let start_x = if *centered {
                        *x - self.spans_width(spans, *scale) / 2.0
                    } else {
                        *x
                    };
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: start_x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: *shadow,
                        },
                        &mut obfuscation_rng,
                    );
                }
                MenuElement::McTextRotated {
                    x,
                    y,
                    pivot,
                    rotation,
                    spans,
                    scale,
                    shadow,
                } => {
                    let start = vertices.len();
                    self.push_text_into(
                        &mut drawn_objects,
                        &mut vertices,
                        spans,
                        McTextDraw {
                            x: *x,
                            y: *y,
                            scale: *scale,
                            drop_shadow: *shadow,
                        },
                        &mut obfuscation_rng,
                    );
                    rotate_verts(&mut vertices[start..], *pivot, *rotation);
                }
                MenuElement::GradientRect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    color_top,
                    color_bottom,
                } => {
                    push_gradient_rect(
                        &mut vertices,
                        *x,
                        *y,
                        *w,
                        *h,
                        *corner_radius,
                        *color_top,
                        *color_bottom,
                    );
                }
                MenuElement::FrostedRect {
                    x,
                    y,
                    w,
                    h,
                    corner_radius,
                    tint,
                } => {
                    push_quad(
                        &mut vertices,
                        *x,
                        *y,
                        *w,
                        *h,
                        0.0,
                        0.0,
                        1.0,
                        1.0,
                        *tint,
                        5.0,
                        [*w, *h],
                        *corner_radius,
                    );
                }
                MenuElement::Favicon {
                    x,
                    y,
                    size,
                    address,
                } => {
                    push_atlas_image(
                        &mut vertices,
                        &self.favicon_regions,
                        &self.sprite_atlas,
                        address,
                        SpriteId::UnknownServer,
                        *x,
                        *y,
                        *size,
                        [1.0, 1.0, 1.0, 1.0],
                    );
                }
                MenuElement::Map { x, y, size, id } => {
                    if let Some(&[u0, v0, u1, v1]) = self.map_regions.get(id) {
                        push_quad(
                            &mut vertices,
                            *x,
                            *y,
                            *size,
                            *size,
                            u0,
                            v0,
                            u1,
                            v1,
                            [1.0; 4],
                            MAP_MODE,
                            [*size, *size],
                            0.0,
                        );
                    }
                }
                MenuElement::MapDecoration {
                    kind,
                    x,
                    y,
                    size,
                    pivot,
                    rotation,
                } => {
                    if let Some(r) = self
                        .sprite_atlas
                        .regions
                        .get(&SpriteId::MapDecoration(*kind))
                    {
                        let start = vertices.len();
                        push_quad(
                            &mut vertices,
                            *x,
                            *y,
                            *size,
                            *size,
                            r.u0,
                            r.v1,
                            r.u1,
                            r.v0,
                            [1.0; 4],
                            2.0,
                            [*size, *size],
                            0.0,
                        );
                        rotate_verts(&mut vertices[start..], *pivot, *rotation);
                    }
                }
                MenuElement::SkinFace {
                    x,
                    y,
                    size,
                    uuid,
                    tint,
                } => {
                    push_atlas_image(
                        &mut vertices,
                        &self.favicon_regions,
                        &self.sprite_atlas,
                        uuid,
                        SpriteId::DefaultHead(
                            default_skin::for_profile(uuid.parse().ok(), None) as u8
                        ),
                        *x,
                        *y,
                        *size,
                        *tint,
                    );
                }
                MenuElement::Vignette {
                    w,
                    h,
                    brightness,
                    warning,
                } => {
                    // Clamps and colour mirror vanilla `Hud.extractVignette`:
                    // nearing the border takes red out of what the vignette
                    // subtracts and adds green and blue, so the edges redden.
                    let b = brightness.clamp(0.0, 1.0);
                    let warning = warning.clamp(0.0, 1.0);
                    let red = b * (1.0 - warning);
                    let green_blue = b + (1.0 - b) * warning;
                    let color = [red, green_blue, green_blue, 1.0];
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.vignette,
                        color,
                        8.0,
                    );
                }
                MenuElement::CreditsVignette { w, h } => {
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.credits_vignette,
                        [1.0; 4],
                        8.0,
                    );
                }
                MenuElement::PumpkinOverlay { w, h } => {
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        self.overlay_uvs.pumpkin,
                        [1.0; 4],
                        7.0,
                    );
                }
                MenuElement::UnderwaterOverlay {
                    w,
                    h,
                    u0,
                    v0,
                    brightness,
                } => {
                    // Vanilla submitWater UVs: U decreases rightward, V
                    // increases downward.
                    push_fullscreen_quad(
                        &mut vertices,
                        *w,
                        *h,
                        [*u0 + 4.0, *v0, *u0, *v0 + 4.0],
                        [*brightness, *brightness, *brightness, 0.1],
                        9.0,
                    );
                }
                MenuElement::SleepOverlay { w, h, amount } => {
                    // Vanilla fills 0x101020 at (int)(220 * amount) alpha.
                    let a = (220.0 * amount).floor() / 255.0;
                    let [r, g, b] = [16.0f32, 16.0, 32.0].map(|c| c / 255.0 * a);
                    push_fullscreen_quad(&mut vertices, *w, *h, [0.0; 4], [r, g, b, a], 10.0);
                }
                _ => {}
            }
        }

        // Deferred tooltips always draw with the normal pipeline.
        if cur_blend != OverlayBlend::Over {
            flush_draw_op(
                &mut draw_ops,
                &mut cmd_start,
                vertices.len() as u32,
                scissor_stack.last().copied(),
                cur_blend,
            );
            cur_blend = OverlayBlend::Over;
        }

        for elem in &deferred_tooltips {
            if let MenuElement::BundleTooltip {
                x,
                y,
                title,
                items,
                item_icons,
                selected,
                weight,
                footer,
                scale,
                screen_w,
                screen_h,
            } = elem
            {
                let draw = McTooltipDraw {
                    x: *x,
                    y: *y,
                    scale: *scale,
                    screen_w: *screen_w,
                    screen_h: *screen_h,
                    widget: None,
                };
                self.push_bundle_tooltip(
                    &mut vertices,
                    &mut drawn_objects,
                    &mut obfuscation_rng,
                    item_atlas_uvs,
                    draw,
                    BundleImage {
                        title,
                        items,
                        item_icons,
                        selected: *selected,
                        weight: *weight,
                        footer,
                    },
                );
                continue;
            }
            let (MenuElement::Tooltip {
                x,
                y,
                scale,
                screen_w,
                screen_h,
                ..
            }
            | MenuElement::TooltipLines {
                x,
                y,
                scale,
                screen_w,
                screen_h,
                ..
            }) = elem
            else {
                continue;
            };
            let draw = McTooltipDraw {
                x: *x,
                y: *y,
                scale: *scale,
                screen_w: *screen_w,
                screen_h: *screen_h,
                widget: match elem {
                    MenuElement::Tooltip { widget, .. } => *widget,
                    _ => None,
                },
            };
            // A plain-text tooltip wraps to its own lines first.
            let wrapped;
            let lines = match elem {
                MenuElement::Tooltip { text, .. } => {
                    wrapped = self
                        .wrap_tooltip_text(text, draw.scale, (draw.screen_w * 0.4).max(100.0))
                        .into_iter()
                        .map(|line| TooltipLine::new(line, [1.0; 4]))
                        .collect::<Vec<_>>();
                    &wrapped
                }
                MenuElement::TooltipLines { lines, .. } => lines,
                _ => continue,
            };
            self.push_tooltip(
                &mut vertices,
                &mut drawn_objects,
                &mut obfuscation_rng,
                draw,
                lines,
            );
        }

        self.obfuscation_rng = obfuscation_rng;
        self.drawn_inline_objects = drawn_objects;

        flush_draw_op(
            &mut draw_ops,
            &mut cmd_start,
            vertices.len() as u32,
            scissor_stack.last().copied(),
            cur_blend,
        );

        MenuMesh {
            vertices,
            ops: draw_ops,
        }
    }

    pub fn text_width(&self, text: &str, scale: f32) -> f32 {
        self.mc_text_width(text, scale)
    }

    pub fn mc_text_width(&self, text: &str, scale: f32) -> f32 {
        self.text_width_in(text, scale, None)
    }

    /// Text width in the SGA (`minecraft:alt`) glyphs.
    pub fn mc_text_width_sga(&self, text: &str, scale: f32) -> f32 {
        self.text_width_in(text, scale, Some("minecraft:alt"))
    }

    fn text_width_in(&self, text: &str, scale: f32, font: Option<&str>) -> f32 {
        let Some(ref gm) = self.mc_glyph_map else {
            return plain_text_width(&self.atlas, text, scale);
        };
        if text.contains(PREFIX_CODE) {
            let mut span = TextSpan::new(text.to_owned(), [1.0; 4]);
            span.font = font.map(str::to_owned);
            return self.spans_width(&[span], scale);
        }
        (run_advance(gm, text, font, false, false) * scale / gm.cell_h as f32).ceil()
    }

    /// Width of a multi-span line, honoring each span's font, bold and inline
    /// objects.
    pub fn spans_width(&self, spans: &[TextSpan], scale: f32) -> f32 {
        let Some(ref gm) = self.mc_glyph_map else {
            return 0.0;
        };
        let raw: f32 = font_spans(spans)
            .iter()
            .map(|s| {
                run_advance(
                    gm,
                    &s.text,
                    s.font.as_deref(),
                    s.bold,
                    s.inline_object.is_some(),
                )
            })
            .sum();
        (raw * scale / gm.cell_h as f32).ceil()
    }

    /// Greedy word-wrap of a plain tooltip string to `max_w`.
    fn wrap_tooltip_text(&self, text: &str, scale: f32, max_w: f32) -> Vec<String> {
        let space_w = self.mc_text_width(" ", scale);
        let mut lines: Vec<String> = Vec::new();
        let mut current = String::new();
        for word in text.split_whitespace() {
            let word_w = self.mc_text_width(word, scale);
            let test_w = if current.is_empty() {
                word_w
            } else {
                self.mc_text_width(&current, scale) + space_w + word_w
            };
            if !current.is_empty() && test_w > max_w {
                lines.push(std::mem::take(&mut current));
                current = word.to_owned();
            } else {
                if !current.is_empty() {
                    current.push(' ');
                }
                current.push_str(word);
            }
        }
        if !current.is_empty() {
            lines.push(current);
        }
        lines
    }

    /// `GuiGraphicsExtractor.tooltip`, which draws nothing when it has no
    /// lines.
    fn push_tooltip(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        draw: McTooltipDraw,
        lines: &[TooltipLine],
    ) {
        let Some(gm) = &self.mc_glyph_map else {
            return;
        };
        if lines.is_empty() {
            return;
        }
        let scale = draw.scale;
        let px = scale / gm.cell_h as f32;
        let line_widths: Vec<f32> = lines
            .iter()
            .map(|line| self.spans_width(&line.spans, scale))
            .collect();
        let content_w = line_widths.iter().copied().fold(0.0f32, f32::max);
        let line_h = scale + 2.0 * px;
        let content_h = if lines.len() == 1 {
            scale
        } else {
            lines.len() as f32 * line_h
        };
        let layout = tooltip_box(draw, px, content_w, content_h);
        self.push_tooltip_frame(vertices, layout.bg, px);

        for (i, (line, line_w)) in lines.iter().zip(&line_widths).enumerate() {
            let line_x = if line.right_align {
                layout.text_x + content_w - line_w
            } else {
                layout.text_x
            };
            self.push_text_into(
                drawn_objects,
                vertices,
                &line.spans,
                McTextDraw {
                    x: line_x,
                    y: tooltip_line_y(layout.text_y, i, line_h, px),
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        }
    }

    /// `TooltipRenderUtil`'s background and frame over `bg`; 9 and 10 are the
    /// two sprites' own `.mcmeta` nine-slice borders.
    fn push_tooltip_frame(&self, vertices: &mut Vec<Vertex>, [x, y, w, h]: [f32; 4], px: f32) {
        let white = [1.0f32; 4];
        if let Some(bg) = self.sprite_atlas.regions.get(&SpriteId::TooltipBackground) {
            push_nine_slice(vertices, x, y, w, h, bg, 9.0 * px, white);
        }
        if let Some(frame) = self.sprite_atlas.regions.get(&SpriteId::TooltipFrame) {
            push_nine_slice(vertices, x, y, w, h, frame, 10.0 * px, white);
        }
    }

    /// `GuiGraphicsExtractor.tooltip` over the bundle's name and its
    /// `ClientBundleTooltip`, all laid out in whole gui units.
    #[allow(clippy::too_many_arguments)]
    fn push_bundle_tooltip(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        draw: McTooltipDraw,
        image: BundleImage<'_>,
    ) {
        let Some(gm) = &self.mc_glyph_map else {
            return;
        };
        let scale = draw.scale;
        let px = scale / gm.cell_h as f32;
        let gui_width = |width: f32| (width / px).round() as i32;
        let white = [1.0f32; 4];
        let text = |vertices: &mut Vec<Vertex>,
                    drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
                    obfuscation_rng: &mut ObfuscationRng,
                    spans: &[TextSpan],
                    x: f32,
                    y: f32| {
            self.push_text_into(
                drawn_objects,
                vertices,
                spans,
                McTextDraw {
                    x,
                    y,
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        };

        let items = image.items;
        let rows = items.len().min(12).div_ceil(4) as i32;
        let empty_lines = if items.is_empty() {
            let description = crate::lang::translate("item.minecraft.bundle.empty.description")
                .unwrap_or("Can hold a mixed stack of items");
            self.wrap_tooltip_text(description, scale, 96.0 * px)
        } else {
            Vec::new()
        };
        // `getHeight`: the grid or the wrapped description, then the bar.
        let body_h = if items.is_empty() {
            empty_lines.len() as i32 * 9
        } else {
            rows * 24
        };
        // The name line is 10 tall and the image follows a 2px first-line gap;
        // each line after the image is 10 more.
        let footer_w = image
            .footer
            .iter()
            .map(|line| gui_width(self.spans_width(&line.spans, scale)));
        let w = footer_w
            .fold(gui_width(self.spans_width(image.title, scale)), i32::max)
            .max(96);
        let image_h = body_h + 21;
        let h = 10 + image_h + 10 * image.footer.len() as i32;
        let layout = tooltip_box(draw, px, w as f32 * px, h as f32 * px);
        self.push_tooltip_frame(vertices, layout.bg, px);
        text(
            vertices,
            drawn_objects,
            obfuscation_rng,
            image.title,
            layout.text_x,
            layout.text_y,
        );

        // `getContentXOffset`.
        let left = layout.text_x + ((w - 96) / 2) as f32 * px;
        let top = layout.text_y + 12.0 * px;
        let centered = |label: &str, center_x: f32| {
            center_x - (gui_width(self.mc_text_width(label, scale)) / 2) as f32 * px
        };
        let sprite = |vertices: &mut Vec<Vertex>, id: SpriteId, x: f32, y: f32, size: f32| {
            if let Some(region) = self.sprite_atlas.regions.get(&id) {
                push_quad(
                    vertices,
                    x,
                    y,
                    size,
                    size,
                    region.u0,
                    region.v0,
                    region.u1,
                    region.v1,
                    white,
                    2.0,
                    [0.0, 0.0],
                    0.0,
                );
            }
        };

        if items.is_empty() {
            let grey = [0.6667, 0.6667, 0.6667, 1.0];
            for (i, line) in empty_lines.iter().enumerate() {
                let spans = [TextSpan::new(line.clone(), grey)];
                text(
                    vertices,
                    drawn_objects,
                    obfuscation_rng,
                    &spans,
                    left,
                    top + (i as i32 * 9) as f32 * px,
                );
            }
        } else {
            let shown_items = &items[..crate::ui::bundle::shown_count(items.len())];
            let mut slot_number = 1;
            for row in 1..=rows {
                for col in 1..=4 {
                    let x = left + (96 - col * 24) as f32 * px;
                    let y = top + ((rows - row) * 24) as f32 * px;
                    if items.len() > 12 && col == 1 && row == 1 {
                        let hidden: i32 =
                            items[shown_items.len()..].iter().map(|s| s.count()).sum();
                        let label = format!("+{hidden}");
                        let label_x = centered(&label, x + 12.0 * px);
                        let spans = [TextSpan::new(label, white)];
                        text(
                            vertices,
                            drawn_objects,
                            obfuscation_rng,
                            &spans,
                            label_x,
                            y + 10.0 * px,
                        );
                        continue;
                    }
                    if slot_number > shown_items.len() {
                        continue;
                    }
                    let visual = shown_items.len() - slot_number;
                    let highlighted = visual as i32 == image.selected;
                    let back = if highlighted {
                        SpriteId::BundleSlotHighlightBack
                    } else {
                        SpriteId::BundleSlotBackground
                    };
                    sprite(vertices, back, x, y, 24.0 * px);
                    if let pomme_item::ItemStack::Present(data) = &shown_items[visual] {
                        self.push_tooltip_item(
                            vertices,
                            drawn_objects,
                            obfuscation_rng,
                            item_atlas_uvs,
                            data,
                            image.item_icons.get(visual),
                            (x + 4.0 * px, y + 4.0 * px),
                            scale,
                            px,
                        );
                    }
                    if highlighted {
                        sprite(
                            vertices,
                            SpriteId::BundleSlotHighlightFront,
                            x,
                            y,
                            24.0 * px,
                        );
                    }
                    slot_number += 1;
                }
            }
            if let Some(pomme_item::ItemStack::Present(data)) = usize::try_from(image.selected)
                .ok()
                .and_then(|i| items.get(i))
            {
                // `extractSelectedItemTooltip`: its own tooltip, centred above.
                let name = crate::ui::common::styled_hover_name(data);
                let center = gui_width(layout.text_x) + w / 2 - 12;
                let anchor = center - gui_width(self.spans_width(&name, scale)) / 2;
                self.push_tooltip(
                    vertices,
                    drawn_objects,
                    obfuscation_rng,
                    McTooltipDraw {
                        x: anchor as f32 * px,
                        y: top - 15.0 * px,
                        ..draw
                    },
                    &[TooltipLine::from_spans(name)],
                );
            }
        }

        // `extractProgressbar`.
        let bar_y = top + (body_h + 4) as f32 * px;
        let fill = image.weight.mul_and_truncate(94).clamp(0, 94) as f32;
        let fill_id = if image.weight.is_full() {
            SpriteId::BundleProgressFull
        } else {
            SpriteId::BundleProgressFill
        };
        if fill > 0.0
            && let Some(region) = self.sprite_atlas.regions.get(&fill_id)
        {
            push_nine_slice(
                vertices,
                left + px,
                bar_y,
                fill * px,
                13.0 * px,
                region,
                2.0 * px,
                white,
            );
        }
        if let Some(region) = self
            .sprite_atlas
            .regions
            .get(&SpriteId::BundleProgressBorder)
        {
            push_nine_slice(
                vertices,
                left,
                bar_y,
                96.0 * px,
                13.0 * px,
                region,
                2.0 * px,
                white,
            );
        }
        let label = if image.weight.0 == 0 {
            crate::lang::translate("item.minecraft.bundle.empty")
        } else if image.weight.is_full() {
            crate::lang::translate("item.minecraft.bundle.full")
        } else {
            None
        };
        if let Some(label) = label {
            let label_x = centered(label, left + 48.0 * px);
            let spans = [TextSpan::new(label.to_owned(), white)];
            text(
                vertices,
                drawn_objects,
                obfuscation_rng,
                &spans,
                label_x,
                bar_y + 3.0 * px,
            );
        }
        for (i, line) in image.footer.iter().enumerate() {
            let y = top + (image_h + 10 * i as i32) as f32 * px;
            text(
                vertices,
                drawn_objects,
                obfuscation_rng,
                &line.spans,
                layout.text_x,
                y,
            );
        }
    }

    /// `GuiGraphicsExtractor.item` plus `itemDecorations` at `(x, y)`: the
    /// icon, then the stack's bar and count.
    #[allow(clippy::too_many_arguments)]
    fn push_tooltip_item(
        &self,
        vertices: &mut Vec<Vertex>,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        obfuscation_rng: &mut ObfuscationRng,
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
        data: &pomme_item::ItemStackData,
        icon: Option<&ItemIcon>,
        (x, y): (f32, f32),
        scale: f32,
        px: f32,
    ) {
        if let Some(uv) =
            icon.and_then(|(model, tints)| item_atlas_uvs.get(&item_icon_atlas_key(model, tints)))
        {
            push_quad(
                vertices,
                x,
                y,
                16.0 * px,
                16.0 * px,
                uv[0],
                uv[1],
                uv[2],
                uv[3],
                [1.0; 4],
                3.0,
                [0.0, 0.0],
                0.0,
            );
        }
        // TODO: the cooldown overlay, as in `common::push_item_icon`.
        if let Some((width, color)) = crate::ui::common::item_bar(data) {
            push_rect(
                vertices,
                x + 2.0 * px,
                y + 13.0 * px,
                13.0 * px,
                2.0 * px,
                0.0,
                [0.0, 0.0, 0.0, 1.0],
            );
            push_rect(
                vertices,
                x + 2.0 * px,
                y + 13.0 * px,
                width as f32 * px,
                px,
                0.0,
                color,
            );
        }
        if data.count > 1 {
            let count = data.count.to_string();
            let count_x = x + 17.0 * px - self.mc_text_width(&count, scale);
            self.push_text_into(
                drawn_objects,
                vertices,
                &[TextSpan::new(count, [1.0; 4])],
                McTextDraw {
                    x: count_x,
                    y: y + 9.0 * px,
                    scale,
                    drop_shadow: true,
                },
                obfuscation_rng,
            );
        }
    }

    /// Pushes Minecraft-font text, or Montserrat before any Minecraft font
    /// has loaded (the first-run download screen).
    #[allow(clippy::too_many_arguments)]
    fn push_text_into(
        &self,
        drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
        vertices: &mut Vec<Vertex>,
        spans: &[TextSpan],
        draw: McTextDraw,
        obfuscation_rng: &mut ObfuscationRng,
    ) {
        let spans = &*font_spans(spans);
        if let Some(gm) = &self.mc_glyph_map {
            let sources = McTextSources {
                gm,
                dynamic_regions: &self.favicon_regions,
                sprite_atlas: &self.sprite_atlas,
            };
            push_mc_text(
                vertices,
                sources,
                spans,
                draw,
                obfuscation_rng,
                drawn_objects,
            );
        } else {
            let mut x = draw.x;
            for span in spans {
                x = push_plain_text(
                    vertices,
                    &self.atlas,
                    x,
                    draw.y,
                    &span.text,
                    draw.scale,
                    span.color,
                );
            }
        }
    }

    /// The inline objects drawn since the last call, which the app loads into
    /// the atlas for the next frame.
    pub fn drain_drawn_inline_objects(
        &mut self,
    ) -> std::collections::hash_map::Drain<'_, String, InlineObject> {
        self.drawn_inline_objects.drain()
    }

    /// Points an inline object's key at one of its animation frames, which
    /// were packed under their own keys.
    pub fn set_inline_object_frame(&mut self, key: &str, frame_key: &str) {
        if let Some(region) = self.favicon_regions.get(frame_key).copied() {
            self.favicon_regions.insert(key.to_owned(), region);
        }
    }
}

pub struct MenuOverlayPipeline {
    pub geometry: MenuGeometry,
    pomme_logo: Option<image::RgbaImage>,
    /// One per [`OverlayBlend`], in its order.
    pipelines: [rhi::backend::RenderPipeline; 3],
    pipeline_layout: rhi::backend::PipelineLayout,
    globals_layout: rhi::backend::BindGroupLayout,
    tex_layout: rhi::backend::BindGroupLayout,
    globals_sets: Vec<rhi::backend::BindGroup>,
    tex_set: rhi::backend::BindGroup,
    tex_slots: TextureSlots,
    globals_buffers: Vec<rhi::backend::Buffer>,
    font: TextureResources,
    sprite: TextureResources,
    item_placeholder: TextureResources,
    mc_font: TextureResources,
    mc_font_color: TextureResources,
    /// Layers in the glyph atlas arrays, which grow as stitching opens pages.
    mc_font_layers: u32,
    mc_font_color_layers: u32,
    /// Glyph atlas layer cap from the device, reused on reload.
    font_layer_limit: u32,
    /// Per frame in flight: the glyph pixels uploaded that frame.
    glyph_staging: Vec<GlyphStaging>,
    /// The frame slot glyphs last flushed from: a slot's staging is filled
    /// once per frame.
    glyph_flush_slot: Option<usize>,
    /// A failed growth of each atlas, grayscale then colour, was warned
    /// about.
    warned_font_growth: [bool; 2],
    vertex_slots: Vec<VertexSlot>,
    favicon: TextureResources,
    favicon_atlas_size: u32,
    map_atlas: TextureResources,
    overlay: TextureResources,
    underwater: TextureResources,
}

impl MenuOverlayPipeline {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        font_sources: FontSources<'_>,
        font_layer_limit: u32,
    ) -> Result<Self, String> {
        let pomme_logo = match load_pomme_logo(resources) {
            Ok(logo) => logo,
            Err(error) => {
                tracing::warn!(%error, id = %POMME_ICON, "Failed to load Pomme logo; omitting the sprite");
                None
            }
        };
        let (geometry, atlases) =
            MenuGeometry::new(font_sources, pomme_logo.as_ref(), font_layer_limit)?;

        let globals_layout =
            rhi::backend::create_bind_group_layout(device, util::VERTEX_FRAGMENT_UNIFORM);
        let tex_layout = rhi::backend::create_bind_group_layout(device, TEXTURES);
        let pipeline_layout =
            rhi::backend::create_pipeline_layout(device, &[globals_layout, tex_layout], None);

        let pipelines = create_pipelines(device, targets, pipeline_layout);

        let (globals_sets, globals_buffers) = util::create_uniform_sets(
            device,
            globals_layout,
            size_of::<[f32; 2]>() as u64,
            "menu_globals",
        );

        let font = rhi::backend::Texture::new(
            device,
            &rhi::TextureDesc {
                format: rhi::TextureFormat::Rgba8Unorm,
                ..util::sampled_texture_desc(
                    "menu_font_atlas",
                    atlases.font.width,
                    atlases.font.height,
                )
            },
        );

        util::upload_image(
            device,
            font.handle(),
            &atlases.font.pixels,
            atlases.font.width,
            atlases.font.height,
            "menu_font_staging",
        );

        let font = TextureResources {
            texture: font,
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
        };

        let sprite = TextureResources {
            texture: atlas_texture(device, "sprite_atlas", &atlases.sprites),
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
        };

        let item_placeholder = placeholder_texture(device, "item_atlas_placeholder", [0; 4]);

        let (mc_font, mc_font_color) =
            create_font_textures(device, geometry.mc_glyph_map.is_some())?;

        let favicon = placeholder_texture(device, "favicon_placeholder", [255; 4]);

        let map_atlas = placeholder_texture(device, "map_placeholder", [0; 4]);

        let overlay = TextureResources {
            texture: util::create_sampled_texture(
                device,
                "camera_overlay",
                &atlases.camera_overlay.pixels,
                atlases.camera_overlay.width,
                atlases.camera_overlay.height,
            ),
            // Both source textures ship mcmeta `blur: true`.
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::LINEAR),
        };

        let (pixels, w, h) = load_overlay_rgba(resources, &UNDERWATER_TEXTURE);
        let underwater = TextureResources {
            texture: util::create_sampled_texture(device, "underwater_overlay", &pixels, w, h),
            // Repeat wrapping: the overlay tiles 4x and scrolls with the look
            // direction.
            sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST_REPEAT),
        };

        // In menu_overlay.frag slot order; blur (4) starts as a font-atlas
        // placeholder until set_blur_texture.
        let slots = [
            font.slot(),
            sprite.slot(),
            item_placeholder.slot(),
            mc_font.slot(),
            font.slot(),
            favicon.slot(),
            overlay.slot(),
            underwater.slot(),
            mc_font_color.slot(),
            map_atlas.slot(),
        ];
        let tex_set = device.create_bind_group(tex_layout, &texture_slot_bindings(&slots));

        let vertex_slots = (0..MAX_FRAMES_IN_FLIGHT)
            .map(|_| VertexSlot::new(device, INITIAL_VERTICES))
            .collect();

        Ok(Self {
            geometry,
            pomme_logo,
            pipelines,
            pipeline_layout,
            globals_layout,
            tex_layout,
            globals_sets,
            tex_set,
            tex_slots: slots,
            globals_buffers,
            font,
            sprite,
            item_placeholder,
            mc_font,
            mc_font_color,
            mc_font_layers: INITIAL_GRAYSCALE_FONT_LAYERS,
            mc_font_color_layers: INITIAL_COLORED_FONT_LAYERS,
            font_layer_limit,
            glyph_staging: (0..MAX_FRAMES_IN_FLIGHT)
                .map(|_| GlyphStaging::default())
                .collect(),
            glyph_flush_slot: None,
            warned_font_growth: [false; 2],
            vertex_slots,
            favicon,
            favicon_atlas_size: 1,
            map_atlas,
            overlay,
            underwater,
        })
    }

    /// Rebuilds the glyph atlases from the current pack stack. Call with the
    /// device idle: the old textures are destroyed right away.
    pub fn reload_minecraft_fonts(
        &mut self,
        device: &rhi::backend::Device,
        font_sources: FontSources<'_>,
    ) -> Result<(), String> {
        let glyph_map = GlyphMap::load(font_sources, self.font_layer_limit)?;
        let (gray, color) = create_font_textures(device, true)?;
        self.tex_slots[3] = gray.slot();
        self.tex_slots[8] = color.slot();
        self.rebind_textures(device);

        destroy_texture_resources(device, &mut std::mem::replace(&mut self.mc_font, gray));
        destroy_texture_resources(
            device,
            &mut std::mem::replace(&mut self.mc_font_color, color),
        );
        self.mc_font_layers = INITIAL_GRAYSCALE_FONT_LAYERS;
        self.mc_font_color_layers = INITIAL_COLORED_FONT_LAYERS;
        self.geometry.mc_glyph_map = Some(glyph_map);
        Ok(())
    }

    pub fn mc_font_texture(&self) -> rhi::backend::TextureHandle {
        self.mc_font.texture.handle()
    }

    pub fn mc_font_color_texture(&self) -> rhi::backend::TextureHandle {
        self.mc_font_color.texture.handle()
    }

    pub fn mc_font_sampler(&self) -> rhi::backend::Sampler {
        self.mc_font.sampler
    }

    #[cfg(feature = "test-harness")]
    pub(crate) fn font_atlas_layers(&self) -> u32 {
        self.mc_font_layers
    }

    pub fn mc_glyph_map(&self) -> Option<&GlyphMap> {
        self.geometry.mc_glyph_map.as_ref()
    }

    /// Builds `elements`' vertices. That stitches the glyphs they use, so it
    /// runs before [`Self::flush_glyph_uploads`] and the render pass.
    pub(crate) fn prepare_mesh(
        &mut self,
        elements: &[MenuElement],
        item_atlas_uvs: &HashMap<String, [f32; 4]>,
    ) -> MenuMesh {
        self.geometry.build(elements, item_atlas_uvs)
    }

    /// Records the upload of the glyphs stitched since the last call, first
    /// growing the atlas arrays when stitching opened pages past them. Runs
    /// outside a render pass. Returns whether the font textures were replaced,
    /// so other pipelines sampling them must rebind.
    pub(crate) fn flush_glyph_uploads(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) -> bool {
        let Some(gm) = &self.geometry.mc_glyph_map else {
            return false;
        };
        debug_assert_ne!(
            self.glyph_flush_slot.replace(frame),
            Some(frame),
            "glyphs flushed twice in one frame"
        );
        let [warned_gray, warned_color] = &mut self.warned_font_growth;
        let atlases = [
            (
                &mut self.mc_font,
                &mut self.mc_font_layers,
                "mc_font_atlas",
                rhi::TextureFormat::R8Unorm,
                gm.wanted_layers(false),
                warned_gray,
            ),
            (
                &mut self.mc_font_color,
                &mut self.mc_font_color_layers,
                "mc_font_color_atlas",
                rhi::TextureFormat::Rgba8Unorm,
                gm.wanted_layers(true),
                warned_color,
            ),
        ];
        let mut grown = false;
        for (font, layers, name, format, wanted, warned) in atlases {
            if wanted <= *layers {
                continue;
            }
            let desc = font_texture_desc(name, format, GLYPH_ATLAS_SIZE, wanted);
            match grow_font_texture(device, &mut font.texture, &desc, *layers) {
                Ok(()) => {
                    tracing::info!("Grew {name} to {wanted} layers");
                    *layers = wanted;
                    grown = true;
                }
                Err(error) => {
                    // The glyphs on the new pages stay queued for a later
                    // frame's growth, and their text samples the last layer
                    // meanwhile. The rest still upload.
                    if !std::mem::replace(warned, true) {
                        tracing::warn!("Failed to grow {name} to {wanted} layers: {error}");
                    }
                }
            }
        }
        if grown {
            self.tex_slots[3] = self.mc_font.slot();
            self.tex_slots[8] = self.mc_font_color.slot();
            self.rebind_textures(device);
        }
        self.upload_glyphs(device, encoder, frame);
        grown
    }

    fn upload_glyphs(
        &mut self,
        device: &rhi::backend::Device,
        encoder: &rhi::backend::CommandEncoder,
        frame: usize,
    ) {
        let Some(gm) = self.geometry.mc_glyph_map.as_mut() else {
            return;
        };
        let layers = [self.mc_font_layers, self.mc_font_color_layers];
        let (bytes, uploads) = gm.pending_uploads();
        if uploads.is_empty() {
            return;
        }
        let staging = match self.glyph_staging[frame].fill(device, bytes) {
            Ok(staging) => staging,
            Err(error) => {
                // The glyphs stay queued for the next frame.
                tracing::warn!("Failed to stage glyph uploads: {error}");
                return;
            }
        };
        for (font, colored) in [(&self.mc_font, false), (&self.mc_font_color, true)] {
            let copies: Vec<_> = uploads
                .iter()
                .filter(|upload| upload.colored == colored && upload.fits(layers))
                .map(|upload| rhi::TexelCopy {
                    buffer_offset: upload.offset as u64,
                    mip_level: 0,
                    layer: upload.layer,
                    origin: [upload.x, upload.y],
                    width: upload.width,
                    height: upload.height,
                })
                .collect();
            if copies.is_empty() {
                continue;
            }
            let texture = font.texture.handle();
            let pages = layers[usize::from(colored)];
            encoder.transition_textures(&[pages_transition(
                texture,
                pages,
                rhi::TextureUse::ShaderRead,
                rhi::TextureUse::CopyDst,
            )]);
            encoder.copy_buffer_to_texture(staging, texture, &copies);
            encoder.transition_textures(&[pages_transition(
                texture,
                pages,
                rhi::TextureUse::CopyDst,
                rhi::TextureUse::ShaderRead,
            )]);
        }
        gm.clear_uploads(layers);
    }

    /// Draws `mesh` with its vertices written from `vertex_base` in the
    /// frame's vertex buffer, returning the next free index, so it can run
    /// more than once per frame (e.g. a backdrop before the blur and a dialog
    /// after).
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn draw_prepared(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        screen_w: f32,
        screen_h: f32,
        mesh: MenuMesh,
        vertex_base: u32,
    ) -> u32 {
        let globals: [f32; 2] = [screen_w, screen_h];
        self.globals_buffers[frame].write(bytemuck::cast_slice(&globals));

        let MenuMesh {
            vertices,
            ops: draw_ops,
        } = mesh;

        if draw_ops.is_empty() {
            return vertex_base;
        }

        let slot = &mut self.vertex_slots[frame];
        // The first draw of a frame runs after the slot's fence, so buffers
        // replaced last time round are no longer in use.
        if vertex_base == 0 && !slot.retired.is_empty() {
            slot.free_retired(device);
        }
        let end = vertex_base as usize + vertices.len();
        if end > slot.capacity {
            let grown = VertexSlot::new(device, end.max(slot.capacity * 2));
            let old = std::mem::replace(slot, grown);
            slot.retired = old.retired;
            slot.retired.push(old.buffer);
        }
        slot.buffer.write_at(
            vertex_base as usize * VERTEX_SIZE,
            bytemuck::cast_slice(&vertices),
        );
        let vertex_buffer = slot.buffer.handle();

        let default_scissor = rhi::Rect::covering(rhi::Extent {
            width: screen_w as u32,
            height: screen_h as u32,
        });

        let pipeline_for = |blend: OverlayBlend| self.pipelines[blend as usize];
        // Bind groups and vertex buffer stay valid across pipeline switches
        // (the pipelines share the layout).
        let mut bound_blend = draw_ops[0].blend;
        pass.set_pipeline(&pipeline_for(bound_blend));
        pass.set_bind_groups(0, &[self.globals_sets[frame], self.tex_set]);
        pass.set_vertex_buffer(0, vertex_buffer);
        for op in &draw_ops {
            if bound_blend != op.blend {
                pass.set_pipeline(&pipeline_for(op.blend));
                bound_blend = op.blend;
            }
            let rect = if let Some(s) = op.scissor {
                rhi::Rect {
                    x: s[0] as u32,
                    y: s[1] as u32,
                    width: s[2] as u32,
                    height: s[3] as u32,
                }
            } else {
                default_scissor
            };
            pass.set_scissor_rect(rect);
            pass.draw(op.count, 1, vertex_base + op.start, 0);
        }
        pass.set_scissor_rect(default_scissor);
        end as u32
    }

    pub fn set_item_atlas(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.set_texture(device, 2, texture, sampler);
    }

    pub fn set_blur_texture(
        &mut self,
        device: &rhi::backend::Device,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.set_texture(device, 4, texture, sampler);
    }

    fn set_texture(
        &mut self,
        device: &rhi::backend::Device,
        slot: usize,
        texture: rhi::backend::TextureHandle,
        sampler: rhi::backend::Sampler,
    ) {
        self.tex_slots[slot] = (texture, sampler);
        self.rebind_textures(device);
    }

    /// Waits for the GPU, which may still be drawing with the old atlas.
    fn replace_atlas(
        &mut self,
        device: &rhi::backend::Device,
        slot: usize,
        resources: fn(&mut Self) -> &mut TextureResources,
        label: &str,
        atlas: &AtlasImage,
    ) {
        device.wait_idle();
        let resources = resources(self);
        std::mem::replace(&mut resources.texture, atlas_texture(device, label, atlas))
            .destroy(device);
        let (texture, sampler) = resources.slot();
        self.set_texture(device, slot, texture, sampler);
    }

    fn rebind_textures(&mut self, device: &rhi::backend::Device) {
        self.tex_set.replace(
            device,
            self.tex_layout,
            &texture_slot_bindings(&self.tex_slots),
        );
    }

    /// Consumes the fonts prepared before activation, without resolving them
    /// again. Missing content clears the logo; I/O/decode errors retain the
    /// last good pixels and atlas without rolling back the already-active
    /// resource view.
    pub(crate) fn reload_resource_images(
        &mut self,
        resources: &dyn ResourceManager,
        device: &rhi::backend::Device,
        prepared: PreparedFontAtlas,
    ) {
        let PreparedFontAtlas { atlas, image: font } = prepared;
        device.wait_idle();
        let font_texture = util::create_sampled_texture(
            device,
            "menu_font_atlas",
            &font.pixels,
            font.width,
            font.height,
        );
        if self.tex_slots[4].0 == self.font.texture.handle() {
            self.tex_slots[4] = (font_texture.handle(), self.font.sampler);
        }
        self.tex_slots[0] = (font_texture.handle(), self.font.sampler);
        self.geometry.atlas = atlas;

        let (overlay, overlay_uvs) = build_camera_overlay_texture(resources);
        let overlay_texture = util::create_sampled_texture(
            device,
            "camera_overlay",
            &overlay.pixels,
            overlay.width,
            overlay.height,
        );
        self.geometry.overlay_uvs = overlay_uvs;
        self.tex_slots[6] = (overlay_texture.handle(), self.overlay.sampler);
        let (pixels, width, height) = load_overlay_rgba(resources, &UNDERWATER_TEXTURE);
        let underwater_texture =
            util::create_sampled_texture(device, "underwater_overlay", &pixels, width, height);
        self.tex_slots[7] = (underwater_texture.handle(), self.underwater.sampler);
        self.rebind_textures(device);
        std::mem::replace(&mut self.font.texture, font_texture).destroy(device);
        std::mem::replace(&mut self.overlay.texture, overlay_texture).destroy(device);
        std::mem::replace(&mut self.underwater.texture, underwater_texture).destroy(device);

        let pomme_logo = match load_pomme_logo(resources) {
            Ok(logo) => logo,
            Err(error) => {
                tracing::warn!(%error, id = %POMME_ICON, "Failed to load Pomme logo; retaining the last good image and atlas");
                return;
            }
        };
        let (atlas, sprites) = build_sprite_atlas(resources, pomme_logo.as_ref());
        self.publish_sprite_atlas(device, atlas, sprites);
        self.pomme_logo = pomme_logo;
    }

    /// Rebuilds the sprite atlas alone, keeping the current logo, for sprites
    /// whose files a theme switch brought in.
    pub(crate) fn reload_sprite_atlas(
        &mut self,
        resources: &dyn ResourceManager,
        device: &rhi::backend::Device,
    ) {
        let (atlas, sprites) = build_sprite_atlas(resources, self.pomme_logo.as_ref());
        self.publish_sprite_atlas(device, atlas, sprites);
    }

    fn publish_sprite_atlas(
        &mut self,
        device: &rhi::backend::Device,
        atlas: SpriteAtlas,
        sprites: AtlasImage,
    ) {
        self.replace_atlas(device, 1, |p| &mut p.sprite, "sprite_atlas", &sprites);
        self.geometry.sprite_atlas = atlas;
    }

    pub fn update_favicon_atlas(
        &mut self,
        device: &rhi::backend::Device,
        favicons: &[(String, Vec<u8>, u32)],
    ) {
        if favicons.is_empty() {
            return;
        }

        let (atlas, regions) = pack_cells(favicons, 64);
        self.replace_atlas(device, 5, |p| &mut p.favicon, "favicon_atlas", &atlas);
        self.geometry.favicon_regions = regions;
        self.favicon_atlas_size = atlas.width;
    }

    pub fn update_map_atlas(
        &mut self,
        device: &rhi::backend::Device,
        maps: &[(i32, Vec<u8>, u32)],
    ) {
        if maps.is_empty() {
            self.geometry.map_regions.clear();
            return;
        }
        let (atlas, regions) = pack_cells(maps, MAP_SIZE as u32);
        self.replace_atlas(device, 9, |p| &mut p.map_atlas, "map_atlas", &atlas);
        self.geometry.map_regions = regions;
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        for pipeline in &mut self.pipelines {
            pipeline.destroy(device);
        }
        self.pipelines = create_pipelines(device, targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.globals_buffers);

        for slot in self.vertex_slots.drain(..) {
            slot.destroy(device);
        }
        for staging in self.glyph_staging.drain(..) {
            staging.destroy(device);
        }

        for res in [
            &mut self.font,
            &mut self.sprite,
            &mut self.item_placeholder,
            &mut self.favicon,
            &mut self.map_atlas,
            &mut self.overlay,
            &mut self.underwater,
            &mut self.mc_font,
            &mut self.mc_font_color,
        ] {
            destroy_texture_resources(device, res);
        }

        for pipeline in &mut self.pipelines {
            pipeline.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.globals_sets.drain(..));
        self.tex_set.destroy(device);
        self.globals_layout.destroy(device);
        self.tex_layout.destroy(device);
    }
}

pub struct TooltipLine {
    pub spans: Vec<TextSpan>,
    /// Aligned against the widest line in the tooltip instead of the left.
    pub right_align: bool,
}

impl TooltipLine {
    pub fn from_spans(spans: Vec<TextSpan>) -> Self {
        Self {
            spans,
            right_align: false,
        }
    }

    /// A single-color line.
    pub fn new(text: String, color: [f32; 4]) -> Self {
        Self::from_spans(vec![TextSpan::new(text, color)])
    }

    /// A single-color right-aligned line.
    pub fn right_aligned(text: String, color: [f32; 4]) -> Self {
        Self {
            right_align: true,
            ..Self::new(text, color)
        }
    }
}

/// An item's model key and tint palette, which together pick its GUI icon.
pub type ItemIcon = (String, Vec<u32>);

pub fn item_icon_atlas_key(item_name: &str, item_tints: &[u32]) -> String {
    use std::fmt::Write as _;

    let mut key = format!("{item_name}#");
    for color in item_tints {
        let _ = write!(key, "{color:06x}-");
    }
    key
}

#[allow(dead_code)]
pub enum MenuElement {
    ScissorPush {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    },
    ScissorPop,
    Rect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        color: [f32; 4],
    },
    Text {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        color: [f32; 4],
        centered: bool,
    },
    TextSpans {
        x: f32,
        y: f32,
        spans: Vec<crate::ui::text::TextSpan>,
        scale: f32,
        centered: bool,
    },
    TextFlat {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        color: [f32; 4],
    },
    Icon {
        x: f32,
        y: f32,
        icon: char,
        scale: f32,
        color: [f32; 4],
    },
    Image {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tint: [f32; 4],
    },
    /// `Image` drawn with vanilla's INVERT blend (`RenderPipelines.CROSSHAIR`).
    ImageInvert {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tint: [f32; 4],
    },
    /// `src_rect` (`[u0, v0, u1, v1]`, fractions of the sprite) stretched
    /// over the rect: `GuiGraphics.blit` of part of a texture.
    SubImage {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        src_rect: [f32; 4],
        tint: [f32; 4],
    },
    NineSlice {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        border: f32,
        tint: [f32; 4],
    },
    ItemIcon {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        item_name: String,
        item_stack: Option<pomme_item::ItemStackData>,
        /// Vanilla GUI `item(...)` supplies the local player as owner;
        /// `fakeItem(...)` supplies none. Its team tints and item model read
        /// it.
        owner: Option<ItemHolder>,
        item_tints: Vec<u32>,
        tint: [f32; 4],
    },
    /// Where `group`'s cooldown overlay goes in the 16-unit slot at `(x, y)`;
    /// the game screen swaps it for the overlay (`resolve_item_cooldowns`).
    ItemCooldown {
        x: f32,
        y: f32,
        scale: f32,
        group: crate::player::item_cooldowns::CooldownGroup,
    },
    McText {
        x: f32,
        y: f32,
        spans: Vec<TextSpan>,
        scale: f32,
        centered: bool,
        shadow: bool,
    },
    /// Vanilla `SplashRenderer`: text laid out unrotated from `(x, y)`, then
    /// spun about `pivot` (radians, clockwise on screen like vanilla's
    /// `Matrix3x2f.rotate`).
    McTextRotated {
        x: f32,
        y: f32,
        pivot: (f32, f32),
        rotation: f32,
        spans: Vec<TextSpan>,
        scale: f32,
        shadow: bool,
    },
    TiledImage {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        sprite: SpriteId,
        tile_size: f32,
        tint: [f32; 4],
    },
    GradientRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        color_top: [f32; 4],
        color_bottom: [f32; 4],
    },
    Tooltip {
        x: f32,
        y: f32,
        text: String,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
        /// The widget the tooltip belongs to, when it is one of
        /// `WidgetTooltipHolder`'s and so keeps clear of it.
        widget: Option<TooltipWidget>,
    },
    /// `ClientBundleTooltip` under the bundle's styled name.
    BundleTooltip {
        x: f32,
        y: f32,
        title: Vec<TextSpan>,
        items: Vec<pomme_item::ItemStack>,
        /// Per-item icons, parallel to `items`; filled by the renderer.
        item_icons: Vec<ItemIcon>,
        selected: i32,
        weight: crate::ui::bundle::Frac,
        /// The tooltip's lines after its name, which follow the image.
        footer: Vec<TooltipLine>,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
    },
    TooltipLines {
        x: f32,
        y: f32,
        lines: Vec<TooltipLine>,
        scale: f32,
        screen_w: f32,
        screen_h: f32,
    },
    FrostedRect {
        x: f32,
        y: f32,
        w: f32,
        h: f32,
        corner_radius: f32,
        tint: [f32; 4],
    },
    Favicon {
        x: f32,
        y: f32,
        size: f32,
        address: String,
    },
    /// A map's colours (`GuiGraphicsExtractor.map`), `size` pixels square.
    Map {
        x: f32,
        y: f32,
        size: f32,
        id: i32,
    },
    /// A map decoration's sprite over `size` pixels square from `(x, y)`,
    /// upside down as `GuiGraphicsExtractor.map` blits it, then turned about
    /// `pivot` (radians, clockwise on screen).
    MapDecoration {
        kind: u8,
        x: f32,
        y: f32,
        size: f32,
        pivot: (f32, f32),
        rotation: f32,
    },
    /// A player's 8x8 skin face, looked up in the shared face/favicon atlas by
    /// UUID; falls back to `DefaultPlayerSkin.get(uuid)`'s face until it loads.
    SkinFace {
        x: f32,
        y: f32,
        size: f32,
        uuid: String,
        tint: [f32; 4],
    },
    /// Split marker for the menu draw: elements before it are rendered into the
    /// scene so the blur pass captures them; elements after are drawn sharp on
    /// top. Used to render the title screen blurred behind the Friends dialog.
    BlurBackdrop,
    /// Vanilla `blurBeforeThisStratum`: elements before it are blurred in
    /// place by the Menu Background Blur, and the rest drawn sharp on top.
    BlurBackground,
    /// Vanilla `PictureInPictureRenderer.blitTexture`: the frame's 3D preview
    /// (player model, enchanting book) draws here, under later elements.
    PictureInPicture,
    /// Vanilla `WinScreen.extractBackground` under the poem: the end portal
    /// over the whole screen. Only as the first element.
    EndPortalBackground,
    /// Drawn by [`super::fire_overlay::FireOverlayPipeline`]. Only ahead of
    /// every other element but `UnderwaterOverlay`.
    FireOverlay,
    /// Full-screen vignette, multiplying the framebuffer down by `brightness`.
    Vignette {
        w: f32,
        h: f32,
        brightness: f32,
        warning: f32,
    },
    /// Vanilla `WinScreen.extractVignette`: the credits vignette over the
    /// whole screen, through the vignette blend.
    CreditsVignette {
        w: f32,
        h: f32,
    },
    /// Full-screen pumpkin-blur camera overlay.
    PumpkinOverlay {
        w: f32,
        h: f32,
    },
    /// Full-screen underwater tint, its 4x-tiled UVs scrolled to `(u0, v0)`.
    UnderwaterOverlay {
        w: f32,
        h: f32,
        u0: f32,
        v0: f32,
        brightness: f32,
    },
    /// Full-screen sleep fade (vanilla Hud.extractSleepOverlay): 0x101020
    /// filled at alpha (int)(220 * amount) / 255.
    SleepOverlay {
        w: f32,
        h: f32,
        amount: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum SpriteId {
    Hotbar,
    HotbarSelection,
    HotbarOffhandLeft,
    HotbarOffhandRight,
    HeartContainer,
    HeartFull,
    HeartHalf,
    HeartAbsorbingFull,
    HeartAbsorbingHalf,
    HeartContainerHardcore,
    HeartHardcoreFull,
    HeartHardcoreHalf,
    HeartAbsorbingHardcoreFull,
    HeartAbsorbingHardcoreHalf,
    HeartVehicleContainer,
    HeartVehicleFull,
    HeartVehicleHalf,
    FoodEmpty,
    FoodFull,
    FoodHalf,
    AirFull,
    AirBursting,
    AirEmpty,
    ArmorEmpty,
    ArmorHalf,
    ArmorFull,
    ExperienceBarBackground,
    ExperienceBarProgress,
    Crosshair,
    CrosshairAttackIndicatorFull,
    CrosshairAttackIndicatorBackground,
    CrosshairAttackIndicatorProgress,
    HotbarAttackIndicatorBackground,
    HotbarAttackIndicatorProgress,
    EffectBackground,
    EffectBackgroundAmbient,
    EffectInventoryBackground,
    EffectInventoryBackgroundAmbient,
    /// Index into `mob_effect::MOB_EFFECTS`.
    MobEffect(u8),
    /// Boss bar sprites, indexed by the wire ordinals: color 0..=6 (pink,
    /// blue, red, green, yellow, purple, white), notch 0..=3 (6/10/12/20).
    BossBarBackground(u8),
    BossBarProgress(u8),
    BossBarNotchedBackground(u8),
    BossBarNotchedProgress(u8),
    ChatModified,
    ToastAdvancement,
    ToastRecipe,
    ToastTutorial,
    ToastMovementKeys,
    ToastMouse,
    ToastTree,
    ToastRecipeBook,
    ToastWoodenPlanks,
    ToastSocialInteractions,
    ToastRightClick,
    JumpBarBackground,
    JumpBarProgress,
    LocatorBarBackground,
    LocatorDotDefault0,
    LocatorDotDefault1,
    LocatorDotDefault2,
    LocatorDotDefault3,
    LocatorDotBowtie,
    /// Stands in for a sprite the server names and no pack has.
    Missing,
    LocatorArrowUp0,
    LocatorArrowUp1,
    LocatorArrowDown0,
    LocatorArrowDown1,
    GameModeSwitcherBackground,
    GameModeSwitcherSlot,
    GameModeSwitcherSelection,
    InventoryBackground,
    CraftingTableBackground,
    FurnaceBackground,
    BlastFurnaceBackground,
    SmokerBackground,
    Generic54Top,
    Generic54Bottom,
    ShulkerBoxBackground,
    HopperBackground,
    DispenserBackground,
    BrewingStandBackground,
    BrewingFuelLength,
    BrewingProgress,
    BrewingBubbles,
    EmptyPotion,
    EmptyBrewingFuel,
    CrafterBackground,
    CrafterDisabledSlot,
    CrafterPoweredRedstone,
    CrafterUnpoweredRedstone,
    AnvilBackground,
    AnvilTextField,
    AnvilTextFieldDisabled,
    AnvilError,
    SmithingBackground,
    SmithingError,
    SpyglassScope,
    BeaconBackground,
    BeaconButton,
    BeaconButtonDisabled,
    BeaconButtonSelected,
    BeaconButtonHighlighted,
    BeaconConfirm,
    BeaconCancel,
    StonecutterBackground,
    StonecutterScroller,
    StonecutterScrollerDisabled,
    StonecutterRecipe,
    StonecutterRecipeHighlighted,
    StonecutterRecipeSelected,
    CartographyTableBackground,
    CartographyTableScaledMap,
    CartographyTableDuplicatedMap,
    CartographyTableMap,
    CartographyTableLocked,
    CartographyTableError,
    LoomBackground,
    LoomError,
    LoomPattern,
    LoomPatternHighlighted,
    LoomPatternSelected,
    LoomScroller,
    LoomScrollerDisabled,
    LoomBannerSlot,
    LoomDyeSlot,
    LoomPatternSlot,
    /// `entity/banner/banner_base`, the flag under its patterns.
    BannerFlag,
    BannerPattern(TextureId),
    VillagerBackground,
    VillagerOutOfStock,
    VillagerXpBarBackground,
    VillagerXpBarCurrent,
    VillagerXpBarResult,
    VillagerScroller,
    VillagerScrollerDisabled,
    VillagerTradeArrow,
    VillagerTradeArrowOutOfStock,
    VillagerDiscountStrikethrough,
    EmptySmithingTemplateArmorTrim,
    EmptySmithingTemplateNetheriteUpgrade,
    EmptySword,
    EmptyPickaxe,
    EmptyAxe,
    EmptyHoe,
    EmptyShovel,
    EmptySpear,
    EmptyNautilusArmor,
    EmptyIngot,
    EmptyRedstoneDust,
    EmptyQuartz,
    EmptyDiamond,
    EmptyEmerald,
    EmptyAmethystShard,
    EnchantingTableBackground,
    EnchantmentSlot,
    EnchantmentSlotDisabled,
    EnchantmentSlotHighlighted,
    EnchantmentLevel1,
    EnchantmentLevel2,
    EnchantmentLevel3,
    EnchantmentLevel1Disabled,
    EnchantmentLevel2Disabled,
    EnchantmentLevel3Disabled,
    EmptyLapisLazuli,
    FurnaceLitProgress,
    FurnaceBurnProgress,
    BlastFurnaceLitProgress,
    BlastFurnaceBurnProgress,
    SmokerLitProgress,
    SmokerBurnProgress,
    CreativeItemsBackground,
    CreativeSearchBackground,
    CreativeInventoryBackground,
    CreativeTabTopUnselected1,
    CreativeTabTopUnselected2,
    CreativeTabTopUnselected3,
    CreativeTabTopUnselected4,
    CreativeTabTopUnselected5,
    CreativeTabTopUnselected6,
    CreativeTabTopUnselected7,
    CreativeTabTopSelected1,
    CreativeTabTopSelected2,
    CreativeTabTopSelected3,
    CreativeTabTopSelected4,
    CreativeTabTopSelected5,
    CreativeTabTopSelected6,
    CreativeTabTopSelected7,
    CreativeTabBottomUnselected1,
    CreativeTabBottomUnselected2,
    CreativeTabBottomUnselected3,
    CreativeTabBottomUnselected4,
    CreativeTabBottomUnselected5,
    CreativeTabBottomUnselected6,
    CreativeTabBottomUnselected7,
    CreativeTabBottomSelected1,
    CreativeTabBottomSelected2,
    CreativeTabBottomSelected3,
    CreativeTabBottomSelected4,
    CreativeTabBottomSelected5,
    CreativeTabBottomSelected6,
    CreativeTabBottomSelected7,
    CreativeScroller,
    CreativeScrollerDisabled,
    EmptyHelmet,
    EmptyChestplate,
    EmptyLeggings,
    EmptyBoots,
    EmptyShield,
    SlotHighlightBack,
    SlotHighlightFront,
    RecipeBookButton,
    RecipeBookButtonHighlighted,
    WidgetTextField,
    WidgetTextFieldHighlighted,
    RecipeBookBackground,
    RecipeBookTab,
    RecipeBookTabSelected,
    RecipeBookFilterEnabled,
    RecipeBookFilterDisabled,
    RecipeBookFilterEnabledHighlighted,
    RecipeBookFilterDisabledHighlighted,
    RecipeBookFurnaceFilterEnabled,
    RecipeBookFurnaceFilterDisabled,
    RecipeBookFurnaceFilterEnabledHighlighted,
    RecipeBookFurnaceFilterDisabledHighlighted,
    RecipeBookSlotCraftable,
    RecipeBookSlotUncraftable,
    RecipeBookSlotManyCraftable,
    RecipeBookSlotManyUncraftable,
    RecipeBookPageForward,
    RecipeBookPageForwardHighlighted,
    RecipeBookPageBackward,
    RecipeBookPageBackwardHighlighted,
    RecipeBookOverlay,
    RecipeBookCraftingOverlay,
    RecipeBookCraftingOverlayHighlighted,
    RecipeBookCraftingOverlayDisabled,
    RecipeBookCraftingOverlayDisabledHighlighted,
    RecipeBookFurnaceOverlay,
    RecipeBookFurnaceOverlayHighlighted,
    RecipeBookFurnaceOverlayDisabled,
    RecipeBookFurnaceOverlayDisabledHighlighted,
    ButtonNormal,
    ButtonHover,
    ButtonDisabled,
    SliderTrack,
    SliderTrackHover,
    SliderHandle,
    SliderHandleHover,
    HeaderSeparator,
    FooterSeparator,
    MenuBackground,
    BundleProgressBorder,
    BundleProgressFill,
    BundleProgressFull,
    BundleSlotBackground,
    BundleSlotHighlightBack,
    BundleSlotHighlightFront,
    TooltipBackground,
    TooltipFrame,
    Scroller,
    ScrollerBackground,
    WarningButton,
    WarningButtonHighlighted,
    Checkbox,
    CheckboxHighlighted,
    CheckboxSelected,
    CheckboxSelectedHighlighted,
    Ping1,
    Ping2,
    Ping3,
    Ping4,
    Ping5,
    PingUnknown,
    ServerJoin,
    ServerJoinHighlighted,
    Tab,
    TabHighlighted,
    TabSelected,
    TabSelectedHighlighted,
    WorldJoin,
    WorldJoinHighlighted,
    WorldError,
    WorldErrorHighlighted,
    ServerMoveUp,
    ServerMoveUpHighlighted,
    ServerMoveDown,
    ServerMoveDownHighlighted,
    UnknownServer,
    Pinging1,
    Pinging2,
    Pinging3,
    Pinging4,
    Pinging5,
    Incompatible,
    Unreachable,
    /// `DefaultPlayerSkin`'s faces, by its index.
    DefaultHead(u8),
    PommeLogo,
    MinecraftLogo,
    /// Pomme's edition strip under the title screen's logo.
    MinecraftEdition,
    /// Vanilla `LogoRenderer.MINECRAFT_EDITION`, for vanilla's own screens.
    JavaEdition,
    BedrockTitle,
    BedrockButton,
    BedrockButtonHover,
    BedrockButtonPressed,
    BedrockOutline,
    BedrockRealms,
    BedrockRealmsHover,
    BedrockRealmsPressed,
    BedrockSocial,
    BedrockSocialHover,
    BedrockBlack,
    BedrockDropdown,
    BedrockDropdownHover,
    BedrockDropdownSelect,
    BedrockRadioOn,
    BedrockRadioOnHover,
    BedrockRadioOff,
    BedrockRadioOffHover,
    IconFriends,
    IconLanguage,
    IconAccessibility,
    FriendsBackground,
    FriendsTab,
    FriendsTabDisabled,
    FriendsTabHighlighted,
    FriendsIllustration,
    FriendsSend,
    FriendsRemove,
    FriendsAccept,
    FriendsReject,
    FriendsCancel,
    NetherPortal,
    SpectatorClose,
    SpectatorScrollLeft,
    SpectatorScrollRight,
    SpectatorTeleportToPlayer,
    SpectatorTeleportToTeam,
    /// `textures/gui/signs/<wood>.png`, by `SIGN_WOOD_NAMES` index.
    Sign(u8),
    /// `textures/gui/hanging_signs/<wood>.png`.
    HangingSign(u8),
    /// `MapDecorationTypes`' sprites, by registry id.
    MapDecoration(u8),
}

pub const CREATIVE_TAB_SPRITES: [[[SpriteId; 7]; 2]; 2] = [
    [
        [
            SpriteId::CreativeTabTopUnselected1,
            SpriteId::CreativeTabTopUnselected2,
            SpriteId::CreativeTabTopUnselected3,
            SpriteId::CreativeTabTopUnselected4,
            SpriteId::CreativeTabTopUnselected5,
            SpriteId::CreativeTabTopUnselected6,
            SpriteId::CreativeTabTopUnselected7,
        ],
        [
            SpriteId::CreativeTabTopSelected1,
            SpriteId::CreativeTabTopSelected2,
            SpriteId::CreativeTabTopSelected3,
            SpriteId::CreativeTabTopSelected4,
            SpriteId::CreativeTabTopSelected5,
            SpriteId::CreativeTabTopSelected6,
            SpriteId::CreativeTabTopSelected7,
        ],
    ],
    [
        [
            SpriteId::CreativeTabBottomUnselected1,
            SpriteId::CreativeTabBottomUnselected2,
            SpriteId::CreativeTabBottomUnselected3,
            SpriteId::CreativeTabBottomUnselected4,
            SpriteId::CreativeTabBottomUnselected5,
            SpriteId::CreativeTabBottomUnselected6,
            SpriteId::CreativeTabBottomUnselected7,
        ],
        [
            SpriteId::CreativeTabBottomSelected1,
            SpriteId::CreativeTabBottomSelected2,
            SpriteId::CreativeTabBottomSelected3,
            SpriteId::CreativeTabBottomSelected4,
            SpriteId::CreativeTabBottomSelected5,
            SpriteId::CreativeTabBottomSelected6,
            SpriteId::CreativeTabBottomSelected7,
        ],
    ],
];

struct SpriteRegion {
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    src_w: f32,
    src_h: f32,
    nine_slice_border: f32,
}

struct SpriteAtlas {
    regions: HashMap<SpriteId, SpriteRegion>,
}

const INV_TEX_W: u32 = 176;
const INV_TEX_H: u32 = 166;

/// Gutter kept on all four sides of every sprite. Sprites are sampled with
/// NEAREST, so a quad edge landing a hair outside its region reads the
/// neighbour; a transparent moat makes that a no-op instead of a smear. Vanilla
/// bakes the same symmetric one-texel pad at mip 0 (`Stitcher.registerSprite`).
const SPRITE_PAD: u32 = 1;

const MAP_MODE: f32 = 11.0;

/// Spins already-built vertices about a screen-space pivot. Every quad the
/// pipeline emits is axis-aligned, so rotation is applied after the fact
/// rather than threaded through each push helper.
fn rotate_verts(verts: &mut [Vertex], pivot: (f32, f32), rotation: f32) {
    let (sin, cos) = rotation.sin_cos();
    for v in verts {
        let dx = v.pos[0] - pivot.0;
        let dy = v.pos[1] - pivot.1;
        v.pos = [pivot.0 + dx * cos - dy * sin, pivot.1 + dx * sin + dy * cos];
    }
}

/// Downscales a straight-alpha sprite, filtering it premultiplied so the
/// transparent border's black stays out of the edge texels' colour. The atlas
/// stores straight alpha and the shader premultiplies at sample time, so a
/// naive filter would darken every anti-aliased edge twice over.
fn downscale_straight_alpha(src: &image::RgbaImage, w: u32, h: u32) -> image::RgbaImage {
    let mut premul = image::Rgba32FImage::new(src.width(), src.height());
    for (dst, src) in premul.pixels_mut().zip(src.pixels()) {
        let a = f32::from(src[3]) / 255.0;
        *dst = image::Rgba([
            f32::from(src[0]) / 255.0 * a,
            f32::from(src[1]) / 255.0 * a,
            f32::from(src[2]) / 255.0 * a,
            a,
        ]);
    }

    // Lanczos rings and the resize clamps each channel on its own, so colour
    // can land above its own alpha; undo the premultiply against that clamp.
    let scaled = image::imageops::resize(&premul, w, h, image::imageops::FilterType::Lanczos3);
    let mut out = image::RgbaImage::new(w, h);
    for (dst, src) in out.pixels_mut().zip(scaled.pixels()) {
        let a = src[3].clamp(0.0, 1.0);
        let straight = |c: f32| {
            if a == 0.0 {
                0
            } else {
                ((c / a).clamp(0.0, 1.0) * 255.0).round() as u8
            }
        };
        *dst = image::Rgba([
            straight(src[0]),
            straight(src[1]),
            straight(src[2]),
            (a * 255.0).round() as u8,
        ]);
    }
    out
}

/// The Bedrock UI textures the Bedrock title screen draws, by path from
/// `textures/ui` without the extension.
const BEDROCK_SPRITES: [(SpriteId, &str); 17] = [
    (SpriteId::BedrockButton, "button_borderless_light"),
    (SpriteId::BedrockButtonHover, "button_borderless_lighthover"),
    (
        SpriteId::BedrockButtonPressed,
        "button_borderless_lightpressed",
    ),
    (SpriteId::BedrockOutline, "focus_border_white"),
    (SpriteId::BedrockRealms, "realms_button_borderless_default"),
    (
        SpriteId::BedrockRealmsHover,
        "realms_button_borderless_hover",
    ),
    (
        SpriteId::BedrockRealmsPressed,
        "realms_button_borderless_hover_pressed",
    ),
    (
        SpriteId::BedrockSocial,
        "socialbuttonicon/social-default-icon",
    ),
    (
        SpriteId::BedrockSocialHover,
        "socialbuttonicon/social-hover-icon",
    ),
    (SpriteId::BedrockBlack, "Black"),
    (SpriteId::BedrockDropdown, "dropdown_background"),
    (SpriteId::BedrockDropdownHover, "dropDownHoverBG"),
    (SpriteId::BedrockDropdownSelect, "dropDownSelectBG"),
    (SpriteId::BedrockRadioOn, "radio_on"),
    (SpriteId::BedrockRadioOnHover, "radio_on_hover"),
    (SpriteId::BedrockRadioOff, "radio_off"),
    (SpriteId::BedrockRadioOffHover, "radio_off_hover"),
];

/// A Bedrock UI file's id: its name lowercased, since Bedrock's capitals
/// (`Black.png`) aren't valid in an id.
fn bedrock_ui_id(stem: &str, extension: &str) -> ResourceId {
    ResourceId::from_parts(
        "bedrock",
        &format!("{}.{extension}", stem.to_ascii_lowercase()),
    )
    .expect("Bedrock sprite stems are valid once lowercased")
}

/// Aliases from each sprite's lowercase id to its file, and the `.json` with
/// its nine-slice beside it, for the Bedrock UI mount.
pub(crate) fn bedrock_ui_aliases() -> std::collections::BTreeMap<ResourceId, std::path::PathBuf> {
    BEDROCK_SPRITES
        .iter()
        .flat_map(|(_, stem)| {
            ["png", "json"].map(|extension| {
                (
                    bedrock_ui_id(stem, extension),
                    std::path::PathBuf::from(format!("{stem}.{extension}")),
                )
            })
        })
        .collect()
}

/// The `nineslice_size` from the `.json` Bedrock keeps beside a texture, in
/// texels. Only the single-number form is read; anything else is unsliced.
fn bedrock_nine_slice(resources: &dyn ResourceManager, stem: &str) -> f32 {
    let id = bedrock_ui_id(stem, "json");
    crate::assets::resource_content(resources, &id)
        .ok()
        .and_then(|content| content.open().ok())
        .and_then(|json| serde_json::from_reader::<_, serde_json::Value>(json).ok())
        .and_then(|meta| meta.get("nineslice_size")?.as_f64())
        .map_or(0.0, |size| size as f32)
}

fn load_pomme_logo(resources: &dyn ResourceManager) -> io::Result<Option<image::RgbaImage>> {
    let Some(resource) = resources.get_resource(&POMME_ICON)? else {
        return Ok(None);
    };
    let content = resource.content();
    let bytes = content.read_all()?;
    let image = image::load_from_memory(&bytes).map_err(|source| {
        io::Error::new(
            io::ErrorKind::InvalidData,
            ResourceError::Io {
                operation: "decode Pomme logo",
                id: Some(content.id().clone()),
                origin: content.origin().clone(),
                source: io::Error::new(io::ErrorKind::InvalidData, source),
            },
        )
    })?;

    // The credits roll draws the mark at 44 GUI units, so 44 * gui_scale px:
    // 176 at 1080p, 264 at 1440p, 396 at 4K on the default auto scale. The
    // atlas sampler is NEAREST, so 256 is the size that straddles that range
    // with the least resampling either way.
    const POMME_LOGO_SIZE: u32 = 256;
    Ok(Some(downscale_straight_alpha(
        &image.to_rgba8(),
        POMME_LOGO_SIZE,
        POMME_LOGO_SIZE,
    )))
}

fn build_sprite_atlas(
    resources: &dyn ResourceManager,
    pomme_logo: Option<&image::RgbaImage>,
) -> (SpriteAtlas, AtlasImage) {
    let sprites = [
        (
            SpriteId::Hotbar,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherBackground,
            resource_id!("minecraft:textures/gui/container/gamemode_switcher.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherSlot,
            resource_id!("minecraft:textures/gui/sprites/gamemode_switcher/slot.png"),
            0.0,
        ),
        (
            SpriteId::GameModeSwitcherSelection,
            resource_id!("minecraft:textures/gui/sprites/gamemode_switcher/selection.png"),
            0.0,
        ),
        (
            SpriteId::HotbarSelection,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_selection.png"),
            0.0,
        ),
        (
            SpriteId::HotbarOffhandLeft,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_offhand_left.png"),
            0.0,
        ),
        (
            SpriteId::HotbarOffhandRight,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_offhand_right.png"),
            0.0,
        ),
        (
            SpriteId::EffectBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/effect_background.png"),
            0.0,
        ),
        (
            SpriteId::EffectBackgroundAmbient,
            resource_id!("minecraft:textures/gui/sprites/hud/effect_background_ambient.png"),
            0.0,
        ),
        (
            SpriteId::EffectInventoryBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/container/inventory/effect_background.png"
            ),
            4.0,
        ),
        (
            SpriteId::EffectInventoryBackgroundAmbient,
            resource_id!(
                "minecraft:textures/gui/sprites/container/inventory/effect_background_ambient.png"
            ),
            4.0,
        ),
        (
            SpriteId::SpectatorClose,
            resource_id!("minecraft:textures/gui/sprites/spectator/close.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorScrollLeft,
            resource_id!("minecraft:textures/gui/sprites/spectator/scroll_left.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorScrollRight,
            resource_id!("minecraft:textures/gui/sprites/spectator/scroll_right.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorTeleportToPlayer,
            resource_id!("minecraft:textures/gui/sprites/spectator/teleport_to_player.png"),
            0.0,
        ),
        (
            SpriteId::SpectatorTeleportToTeam,
            resource_id!("minecraft:textures/gui/sprites/spectator/teleport_to_team.png"),
            0.0,
        ),
        (
            SpriteId::HeartContainer,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/container.png"),
            0.0,
        ),
        (
            SpriteId::HeartFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/full.png"),
            0.0,
        ),
        (
            SpriteId::HeartHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/half.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartContainerHardcore,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/container_hardcore.png"),
            0.0,
        ),
        (
            SpriteId::HeartHardcoreFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/hardcore_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartHardcoreHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/hardcore_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHardcoreFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_hardcore_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartAbsorbingHardcoreHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/absorbing_hardcore_half.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleContainer,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_container.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleFull,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_full.png"),
            0.0,
        ),
        (
            SpriteId::HeartVehicleHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/heart/vehicle_half.png"),
            0.0,
        ),
        (
            SpriteId::FoodEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/food_empty.png"),
            0.0,
        ),
        (
            SpriteId::FoodFull,
            resource_id!("minecraft:textures/gui/sprites/hud/food_full.png"),
            0.0,
        ),
        (
            SpriteId::FoodHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/food_half.png"),
            0.0,
        ),
        (
            SpriteId::AirFull,
            resource_id!("minecraft:textures/gui/sprites/hud/air.png"),
            0.0,
        ),
        (
            SpriteId::AirBursting,
            resource_id!("minecraft:textures/gui/sprites/hud/air_bursting.png"),
            0.0,
        ),
        (
            SpriteId::AirEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/air_empty.png"),
            0.0,
        ),
        (
            SpriteId::ArmorEmpty,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_empty.png"),
            0.0,
        ),
        (
            SpriteId::ArmorHalf,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_half.png"),
            0.0,
        ),
        (
            SpriteId::ArmorFull,
            resource_id!("minecraft:textures/gui/sprites/hud/armor_full.png"),
            0.0,
        ),
        (
            SpriteId::ExperienceBarBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/experience_bar_background.png"),
            0.0,
        ),
        (
            SpriteId::ExperienceBarProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/experience_bar_progress.png"),
            0.0,
        ),
        (
            SpriteId::Crosshair,
            resource_id!("minecraft:textures/gui/sprites/hud/crosshair.png"),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorFull,
            resource_id!("minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_full.png"),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::CrosshairAttackIndicatorProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/crosshair_attack_indicator_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::HotbarAttackIndicatorBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/hud/hotbar_attack_indicator_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::HotbarAttackIndicatorProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/hotbar_attack_indicator_progress.png"),
            0.0,
        ),
        (
            SpriteId::JumpBarBackground,
            resource_id!("minecraft:textures/gui/sprites/hud/jump_bar_background.png"),
            0.0,
        ),
        (
            SpriteId::JumpBarProgress,
            resource_id!("minecraft:textures/gui/sprites/hud/jump_bar_progress.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault0,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_0.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_1.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault2,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_2.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotDefault3,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/default_3.png"),
            0.0,
        ),
        (
            SpriteId::LocatorDotBowtie,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_dot/bowtie.png"),
            0.0,
        ),
        (
            SpriteId::EmptyHelmet,
            resource_id!("minecraft:textures/gui/sprites/container/slot/helmet.png"),
            0.0,
        ),
        (
            SpriteId::EmptyChestplate,
            resource_id!("minecraft:textures/gui/sprites/container/slot/chestplate.png"),
            0.0,
        ),
        (
            SpriteId::EmptyLeggings,
            resource_id!("minecraft:textures/gui/sprites/container/slot/leggings.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBoots,
            resource_id!("minecraft:textures/gui/sprites/container/slot/boots.png"),
            0.0,
        ),
        (
            SpriteId::EmptyShield,
            resource_id!("minecraft:textures/gui/sprites/container/slot/shield.png"),
            0.0,
        ),
        (
            SpriteId::SlotHighlightBack,
            resource_id!("minecraft:textures/gui/sprites/container/slot_highlight_back.png"),
            0.0,
        ),
        (
            SpriteId::SlotHighlightFront,
            resource_id!("minecraft:textures/gui/sprites/container/slot_highlight_front.png"),
            0.0,
        ),
        (
            SpriteId::AnvilTextField,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/text_field.png"),
            0.0,
        ),
        (
            SpriteId::AnvilTextFieldDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/text_field_disabled.png"),
            0.0,
        ),
        (
            SpriteId::AnvilError,
            resource_id!("minecraft:textures/gui/sprites/container/anvil/error.png"),
            0.0,
        ),
        (
            SpriteId::SmithingError,
            resource_id!("minecraft:textures/gui/sprites/container/smithing/error.png"),
            0.0,
        ),
        (
            SpriteId::SpyglassScope,
            resource_id!("minecraft:textures/misc/spyglass_scope.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButton,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_disabled.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonSelected,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_selected.png"),
            0.0,
        ),
        (
            SpriteId::BeaconButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::BeaconConfirm,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/confirm.png"),
            0.0,
        ),
        (
            SpriteId::BeaconCancel,
            resource_id!("minecraft:textures/gui/sprites/container/beacon/cancel.png"),
            0.0,
        ),
        (
            SpriteId::LoomError,
            resource_id!("minecraft:textures/gui/sprites/container/loom/error.png"),
            0.0,
        ),
        (
            SpriteId::LoomPattern,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern.png"),
            0.0,
        ),
        (
            SpriteId::LoomPatternHighlighted,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::LoomPatternSelected,
            resource_id!("minecraft:textures/gui/sprites/container/loom/pattern_selected.png"),
            0.0,
        ),
        (
            SpriteId::LoomScroller,
            resource_id!("minecraft:textures/gui/sprites/container/loom/scroller.png"),
            0.0,
        ),
        (
            SpriteId::LoomScrollerDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/loom/scroller_disabled.png"),
            0.0,
        ),
        (
            SpriteId::LoomBannerSlot,
            resource_id!("minecraft:textures/gui/sprites/container/slot/banner.png"),
            0.0,
        ),
        (
            SpriteId::LoomDyeSlot,
            resource_id!("minecraft:textures/gui/sprites/container/slot/dye.png"),
            0.0,
        ),
        (
            SpriteId::LoomPatternSlot,
            resource_id!("minecraft:textures/gui/sprites/container/slot/banner_pattern.png"),
            0.0,
        ),
        (
            SpriteId::BannerFlag,
            resource_id!("minecraft:textures/entity/banner/banner_base.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterScroller,
            resource_id!("minecraft:textures/gui/sprites/container/stonecutter/scroller.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterScrollerDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/scroller_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipe,
            resource_id!("minecraft:textures/gui/sprites/container/stonecutter/recipe.png"),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipeHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/recipe_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::StonecutterRecipeSelected,
            resource_id!(
                "minecraft:textures/gui/sprites/container/stonecutter/recipe_selected.png"
            ),
            0.0,
        ),
        (
            SpriteId::CartographyTableScaledMap,
            resource_id!(
                "minecraft:textures/gui/sprites/container/cartography_table/scaled_map.png"
            ),
            0.0,
        ),
        (
            SpriteId::CartographyTableDuplicatedMap,
            resource_id!(
                "minecraft:textures/gui/sprites/container/cartography_table/duplicated_map.png"
            ),
            0.0,
        ),
        (
            SpriteId::CartographyTableMap,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/map.png"),
            0.0,
        ),
        (
            SpriteId::CartographyTableLocked,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/locked.png"),
            0.0,
        ),
        (
            SpriteId::CartographyTableError,
            resource_id!("minecraft:textures/gui/sprites/container/cartography_table/error.png"),
            0.0,
        ),
        (
            SpriteId::VillagerOutOfStock,
            resource_id!("minecraft:textures/gui/sprites/container/villager/out_of_stock.png"),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarBackground,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_background.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarCurrent,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_current.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerXpBarResult,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/experience_bar_result.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerScroller,
            resource_id!("minecraft:textures/gui/sprites/container/villager/scroller.png"),
            0.0,
        ),
        (
            SpriteId::VillagerScrollerDisabled,
            resource_id!("minecraft:textures/gui/sprites/container/villager/scroller_disabled.png"),
            0.0,
        ),
        (
            SpriteId::VillagerTradeArrow,
            resource_id!("minecraft:textures/gui/sprites/container/villager/trade_arrow.png"),
            0.0,
        ),
        (
            SpriteId::VillagerTradeArrowOutOfStock,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/trade_arrow_out_of_stock.png"
            ),
            0.0,
        ),
        (
            SpriteId::VillagerDiscountStrikethrough,
            resource_id!(
                "minecraft:textures/gui/sprites/container/villager/discount_strikethrough.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySmithingTemplateArmorTrim,
            resource_id!(
                "minecraft:textures/gui/sprites/container/slot/smithing_template_armor_trim.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySmithingTemplateNetheriteUpgrade,
            resource_id!(
                "minecraft:textures/gui/sprites/container/slot/smithing_template_netherite_upgrade.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptySword,
            resource_id!("minecraft:textures/gui/sprites/container/slot/sword.png"),
            0.0,
        ),
        (
            SpriteId::EmptyPickaxe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/pickaxe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyAxe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/axe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyHoe,
            resource_id!("minecraft:textures/gui/sprites/container/slot/hoe.png"),
            0.0,
        ),
        (
            SpriteId::EmptyShovel,
            resource_id!("minecraft:textures/gui/sprites/container/slot/shovel.png"),
            0.0,
        ),
        (
            SpriteId::EmptySpear,
            resource_id!("minecraft:textures/gui/sprites/container/slot/spear.png"),
            0.0,
        ),
        (
            SpriteId::EmptyNautilusArmor,
            resource_id!("minecraft:textures/gui/sprites/container/slot/nautilus_armor.png"),
            0.0,
        ),
        (
            SpriteId::EmptyIngot,
            resource_id!("minecraft:textures/gui/sprites/container/slot/ingot.png"),
            0.0,
        ),
        (
            SpriteId::EmptyRedstoneDust,
            resource_id!("minecraft:textures/gui/sprites/container/slot/redstone_dust.png"),
            0.0,
        ),
        (
            SpriteId::EmptyQuartz,
            resource_id!("minecraft:textures/gui/sprites/container/slot/quartz.png"),
            0.0,
        ),
        (
            SpriteId::EmptyDiamond,
            resource_id!("minecraft:textures/gui/sprites/container/slot/diamond.png"),
            0.0,
        ),
        (
            SpriteId::EmptyEmerald,
            resource_id!("minecraft:textures/gui/sprites/container/slot/emerald.png"),
            0.0,
        ),
        (
            SpriteId::EmptyAmethystShard,
            resource_id!("minecraft:textures/gui/sprites/container/slot/amethyst_shard.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlot,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlotDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentSlotHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/enchantment_slot_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel1,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_1.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel2,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_2.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel3,
            resource_id!("minecraft:textures/gui/sprites/container/enchanting_table/level_3.png"),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel1Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_1_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel2Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_2_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EnchantmentLevel3Disabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/enchanting_table/level_3_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::EmptyLapisLazuli,
            resource_id!("minecraft:textures/gui/sprites/container/slot/lapis_lazuli.png"),
            0.0,
        ),
        (
            SpriteId::EmptyPotion,
            resource_id!("minecraft:textures/gui/sprites/container/slot/potion.png"),
            0.0,
        ),
        (
            SpriteId::EmptyBrewingFuel,
            resource_id!("minecraft:textures/gui/sprites/container/slot/brewing_fuel.png"),
            0.0,
        ),
        (
            SpriteId::BrewingFuelLength,
            resource_id!("minecraft:textures/gui/sprites/container/brewing_stand/fuel_length.png"),
            0.0,
        ),
        (
            SpriteId::BrewingProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/container/brewing_stand/brew_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::BrewingBubbles,
            resource_id!("minecraft:textures/gui/sprites/container/brewing_stand/bubbles.png"),
            0.0,
        ),
        (
            SpriteId::CrafterDisabledSlot,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/disabled_slot.png"),
            0.0,
        ),
        (
            SpriteId::CrafterPoweredRedstone,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/powered_redstone.png"),
            0.0,
        ),
        (
            SpriteId::CrafterUnpoweredRedstone,
            resource_id!("minecraft:textures/gui/sprites/container/crafter/unpowered_redstone.png"),
            0.0,
        ),
        (
            SpriteId::FurnaceLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/furnace/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::FurnaceBurnProgress,
            resource_id!("minecraft:textures/gui/sprites/container/furnace/burn_progress.png"),
            0.0,
        ),
        (
            SpriteId::BlastFurnaceLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/blast_furnace/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::BlastFurnaceBurnProgress,
            resource_id!(
                "minecraft:textures/gui/sprites/container/blast_furnace/burn_progress.png"
            ),
            0.0,
        ),
        (
            SpriteId::SmokerLitProgress,
            resource_id!("minecraft:textures/gui/sprites/container/smoker/lit_progress.png"),
            0.0,
        ),
        (
            SpriteId::SmokerBurnProgress,
            resource_id!("minecraft:textures/gui/sprites/container/smoker/burn_progress.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookButton,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/button.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::WidgetTextField,
            resource_id!("minecraft:textures/gui/sprites/widget/text_field.png"),
            1.0,
        ),
        (
            SpriteId::WidgetTextFieldHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/text_field_highlighted.png"),
            1.0,
        ),
        (
            SpriteId::RecipeBookTab,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/tab.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookTabSelected,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/tab_selected.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterEnabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/filter_enabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/filter_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterEnabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/filter_enabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFilterDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/filter_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterEnabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_filter_enabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_filter_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterEnabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_filter_enabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceFilterDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_filter_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotCraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_craftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotUncraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_uncraftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotManyCraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_many_craftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookSlotManyUncraftable,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/slot_many_uncraftable.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageForward,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_forward.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageForwardHighlighted,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_forward_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageBackward,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/page_backward.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookPageBackwardHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/page_backward_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/overlay_recipe.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/crafting_overlay.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookCraftingOverlayDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/crafting_overlay_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlay,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_overlay.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_overlay_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayDisabled,
            resource_id!("minecraft:textures/gui/sprites/recipe_book/furnace_overlay_disabled.png"),
            0.0,
        ),
        (
            SpriteId::RecipeBookFurnaceOverlayDisabledHighlighted,
            resource_id!(
                "minecraft:textures/gui/sprites/recipe_book/furnace_overlay_disabled_highlighted.png"
            ),
            0.0,
        ),
        (
            SpriteId::ButtonNormal,
            resource_id!("minecraft:textures/gui/sprites/widget/button.png"),
            3.0,
        ),
        (
            SpriteId::ButtonHover,
            resource_id!("minecraft:textures/gui/sprites/widget/button_highlighted.png"),
            3.0,
        ),
        (
            SpriteId::ButtonDisabled,
            resource_id!("minecraft:textures/gui/sprites/widget/button_disabled.png"),
            1.0,
        ),
        (
            SpriteId::SliderTrack,
            resource_id!("minecraft:textures/gui/sprites/widget/slider.png"),
            1.0,
        ),
        (
            SpriteId::SliderTrackHover,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_highlighted.png"),
            1.0,
        ),
        (
            SpriteId::SliderHandle,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_handle.png"),
            0.0,
        ),
        (
            SpriteId::SliderHandleHover,
            resource_id!("minecraft:textures/gui/sprites/widget/slider_handle_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::HeaderSeparator,
            resource_id!("minecraft:textures/gui/inworld_header_separator.png"),
            0.0,
        ),
        (
            SpriteId::FooterSeparator,
            resource_id!("minecraft:textures/gui/inworld_footer_separator.png"),
            0.0,
        ),
        (
            SpriteId::MenuBackground,
            resource_id!("minecraft:textures/gui/inworld_menu_background.png"),
            0.0,
        ),
        (
            SpriteId::BundleProgressBorder,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_border.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleProgressFill,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_fill.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleProgressFull,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/bundle_progressbar_full.png"
            ),
            2.0,
        ),
        (
            SpriteId::BundleSlotBackground,
            resource_id!("minecraft:textures/gui/sprites/container/bundle/slot_background.png"),
            0.0,
        ),
        (
            SpriteId::BundleSlotHighlightBack,
            resource_id!("minecraft:textures/gui/sprites/container/bundle/slot_highlight_back.png"),
            0.0,
        ),
        (
            SpriteId::BundleSlotHighlightFront,
            resource_id!(
                "minecraft:textures/gui/sprites/container/bundle/slot_highlight_front.png"
            ),
            0.0,
        ),
        (
            SpriteId::TooltipBackground,
            resource_id!("minecraft:textures/gui/sprites/tooltip/background.png"),
            9.0,
        ),
        (
            SpriteId::TooltipFrame,
            resource_id!("minecraft:textures/gui/sprites/tooltip/frame.png"),
            10.0,
        ),
        (
            SpriteId::Scroller,
            resource_id!("minecraft:textures/gui/sprites/widget/scroller.png"),
            1.0,
        ),
        (
            SpriteId::ScrollerBackground,
            resource_id!("minecraft:textures/gui/sprites/widget/scroller_background.png"),
            1.0,
        ),
        // `DialogScreen.WARNING_BUTTON_SPRITES` and `Checkbox`, all plain
        // 20x20 blits.
        (
            SpriteId::WarningButton,
            resource_id!("minecraft:textures/gui/sprites/dialog/warning_button.png"),
            0.0,
        ),
        (
            SpriteId::WarningButtonHighlighted,
            resource_id!("minecraft:textures/gui/sprites/dialog/warning_button_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::Checkbox,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxSelected,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_selected.png"),
            0.0,
        ),
        (
            SpriteId::CheckboxSelectedHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/checkbox_selected_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::FriendsBackground,
            resource_id!("minecraft:textures/gui/sprites/friends/background.png"),
            8.0,
        ),
        // `CommonButtons` icons for the title screen's bottom row.
        (
            SpriteId::IconFriends,
            resource_id!("minecraft:textures/gui/sprites/friends/friends.png"),
            0.0,
        ),
        (
            SpriteId::IconLanguage,
            resource_id!("minecraft:textures/gui/sprites/icon/language.png"),
            0.0,
        ),
        (
            SpriteId::IconAccessibility,
            resource_id!("minecraft:textures/gui/sprites/icon/accessibility.png"),
            0.0,
        ),
        (
            SpriteId::FriendsTab,
            resource_id!("minecraft:textures/gui/sprites/friends/button.png"),
            3.0,
        ),
        (
            SpriteId::FriendsTabDisabled,
            resource_id!("minecraft:textures/gui/sprites/friends/button_disabled.png"),
            1.0,
        ),
        (
            SpriteId::FriendsTabHighlighted,
            resource_id!("minecraft:textures/gui/sprites/friends/button_highlighted.png"),
            3.0,
        ),
        (
            SpriteId::FriendsIllustration,
            resource_id!("minecraft:textures/gui/sprites/friends/illustrations_00.png"),
            0.0,
        ),
        (
            SpriteId::FriendsSend,
            resource_id!("minecraft:textures/gui/sprites/friends/send_request.png"),
            0.0,
        ),
        (
            SpriteId::FriendsRemove,
            resource_id!("minecraft:textures/gui/sprites/friends/remove.png"),
            0.0,
        ),
        (
            SpriteId::FriendsAccept,
            resource_id!("minecraft:textures/gui/sprites/friends/accept.png"),
            0.0,
        ),
        (
            SpriteId::FriendsReject,
            resource_id!("minecraft:textures/gui/sprites/friends/reject.png"),
            0.0,
        ),
        (
            SpriteId::FriendsCancel,
            resource_id!("minecraft:textures/gui/sprites/friends/cancel.png"),
            0.0,
        ),
        (
            SpriteId::Ping1,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_1.png"),
            0.0,
        ),
        (
            SpriteId::Ping2,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_2.png"),
            0.0,
        ),
        (
            SpriteId::Ping3,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_3.png"),
            0.0,
        ),
        (
            SpriteId::Ping4,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_4.png"),
            0.0,
        ),
        (
            SpriteId::Ping5,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_5.png"),
            0.0,
        ),
        (
            SpriteId::PingUnknown,
            resource_id!("minecraft:textures/gui/sprites/icon/ping_unknown.png"),
            0.0,
        ),
        (
            SpriteId::ServerJoin,
            resource_id!("minecraft:textures/gui/sprites/server_list/join.png"),
            0.0,
        ),
        (
            SpriteId::Tab,
            resource_id!("minecraft:textures/gui/sprites/widget/tab.png"),
            2.0,
        ),
        (
            SpriteId::TabHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_highlighted.png"),
            2.0,
        ),
        (
            SpriteId::TabSelected,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_selected.png"),
            2.0,
        ),
        (
            SpriteId::TabSelectedHighlighted,
            resource_id!("minecraft:textures/gui/sprites/widget/tab_selected_highlighted.png"),
            2.0,
        ),
        (
            SpriteId::WorldJoin,
            resource_id!("minecraft:textures/gui/sprites/world_list/join.png"),
            0.0,
        ),
        (
            SpriteId::WorldJoinHighlighted,
            resource_id!("minecraft:textures/gui/sprites/world_list/join_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::WorldError,
            resource_id!("minecraft:textures/gui/sprites/world_list/error.png"),
            0.0,
        ),
        (
            SpriteId::WorldErrorHighlighted,
            resource_id!("minecraft:textures/gui/sprites/world_list/error_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerJoinHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/join_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveUp,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_up.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveUpHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_up_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveDown,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_down.png"),
            0.0,
        ),
        (
            SpriteId::ServerMoveDownHighlighted,
            resource_id!("minecraft:textures/gui/sprites/server_list/move_down_highlighted.png"),
            0.0,
        ),
        (
            SpriteId::UnknownServer,
            resource_id!("minecraft:textures/misc/unknown_server.png"),
            0.0,
        ),
        (
            SpriteId::Pinging1,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_1.png"),
            0.0,
        ),
        (
            SpriteId::Pinging2,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_2.png"),
            0.0,
        ),
        (
            SpriteId::Pinging3,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_3.png"),
            0.0,
        ),
        (
            SpriteId::Pinging4,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_4.png"),
            0.0,
        ),
        (
            SpriteId::Pinging5,
            resource_id!("minecraft:textures/gui/sprites/server_list/pinging_5.png"),
            0.0,
        ),
        (
            SpriteId::Incompatible,
            resource_id!("minecraft:textures/gui/sprites/server_list/incompatible.png"),
            0.0,
        ),
        (
            SpriteId::Unreachable,
            resource_id!("minecraft:textures/gui/sprites/server_list/unreachable.png"),
            0.0,
        ),
        (
            SpriteId::CreativeScroller,
            resource_id!(
                "minecraft:textures/gui/sprites/container/creative_inventory/scroller.png"
            ),
            0.0,
        ),
        (
            SpriteId::CreativeScrollerDisabled,
            resource_id!(
                "minecraft:textures/gui/sprites/container/creative_inventory/scroller_disabled.png"
            ),
            0.0,
        ),
        (
            SpriteId::ChatModified,
            resource_id!("minecraft:textures/gui/sprites/icon/chat_modified.png"),
            0.0,
        ),
        (
            SpriteId::ToastAdvancement,
            resource_id!("minecraft:textures/gui/sprites/toast/advancement.png"),
            0.0,
        ),
        (
            SpriteId::ToastRecipe,
            resource_id!("minecraft:textures/gui/sprites/toast/recipe.png"),
            0.0,
        ),
        (
            SpriteId::ToastTutorial,
            resource_id!("minecraft:textures/gui/sprites/toast/tutorial.png"),
            3.0,
        ),
        (
            SpriteId::ToastMovementKeys,
            resource_id!("minecraft:textures/gui/sprites/toast/movement_keys.png"),
            0.0,
        ),
        (
            SpriteId::ToastMouse,
            resource_id!("minecraft:textures/gui/sprites/toast/mouse.png"),
            0.0,
        ),
        (
            SpriteId::ToastTree,
            resource_id!("minecraft:textures/gui/sprites/toast/tree.png"),
            0.0,
        ),
        (
            SpriteId::ToastRecipeBook,
            resource_id!("minecraft:textures/gui/sprites/toast/recipe_book.png"),
            0.0,
        ),
        (
            SpriteId::ToastWoodenPlanks,
            resource_id!("minecraft:textures/gui/sprites/toast/wooden_planks.png"),
            0.0,
        ),
        (
            SpriteId::ToastSocialInteractions,
            resource_id!("minecraft:textures/gui/sprites/toast/social_interactions.png"),
            0.0,
        ),
        (
            SpriteId::ToastRightClick,
            resource_id!("minecraft:textures/gui/sprites/toast/right_click.png"),
            0.0,
        ),
    ];

    let effect_icons = crate::mob_effect::MOB_EFFECTS
        .iter()
        .enumerate()
        .map(|(i, info)| {
            (
                SpriteId::MobEffect(i as u8),
                ResourceId::from_parts(
                    "minecraft",
                    &format!("textures/mob_effect/{}.png", info.name),
                )
                .expect("valid effect icon resource ID"),
                0.0,
            )
        });
    let mut boss_bar_sprites: Vec<(SpriteId, ResourceId, f32)> = Vec::new();
    let mut boss_bar_sprite = |id: SpriteId, name: &str, kind: &str| {
        boss_bar_sprites.push((
            id,
            ResourceId::from_parts(
                "minecraft",
                &format!("textures/gui/sprites/boss_bar/{name}_{kind}.png"),
            )
            .expect("valid boss bar resource ID"),
            0.0,
        ));
    };
    let colors = ["pink", "blue", "red", "green", "yellow", "purple", "white"];
    for (i, name) in colors.iter().enumerate() {
        boss_bar_sprite(SpriteId::BossBarBackground(i as u8), name, "background");
        boss_bar_sprite(SpriteId::BossBarProgress(i as u8), name, "progress");
    }
    let notches = ["notched_6", "notched_10", "notched_12", "notched_20"];
    for (i, name) in notches.iter().enumerate() {
        boss_bar_sprite(
            SpriteId::BossBarNotchedBackground(i as u8),
            name,
            "background",
        );
        boss_bar_sprite(SpriteId::BossBarNotchedProgress(i as u8), name, "progress");
    }
    let mut images: Vec<(SpriteId, Vec<u8>, u32, u32, f32)> = Vec::new();
    let sign_sprites = crate::world::block_entity::SIGN_WOOD_NAMES
        .iter()
        .enumerate()
        .flat_map(|(i, name)| {
            [
                (
                    SpriteId::Sign(i as u8),
                    ResourceId::from_parts("minecraft", &format!("textures/gui/signs/{name}.png"))
                        .expect("valid sign resource ID"),
                    0.0,
                ),
                (
                    SpriteId::HangingSign(i as u8),
                    ResourceId::from_parts(
                        "minecraft",
                        &format!("textures/gui/hanging_signs/{name}.png"),
                    )
                    .expect("valid hanging sign resource ID"),
                    0.0,
                ),
            ]
        });
    let map_decoration_sprites = DECORATION_TYPES.iter().enumerate().map(|(i, kind)| {
        (
            SpriteId::MapDecoration(i as u8),
            ResourceId::from_parts(
                "minecraft",
                &format!("textures/map/decorations/{}.png", kind.asset),
            )
            .expect("valid map decoration resource ID"),
            0.0,
        )
    });
    let banner_patterns = entity_texture_ids(resources, BANNER_PATTERN_DIR)
        .into_iter()
        .map(|(asset, id)| (SpriteId::BannerPattern(TextureId::intern(&asset)), id, 0.0));
    for (id, asset_key, border) in sprites
        .into_iter()
        .chain(banner_patterns)
        .chain(effect_icons)
        .chain(boss_bar_sprites)
        .chain(sign_sprites)
        .chain(map_decoration_sprites)
    {
        match load_resource_image(resources, &asset_key) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let w = rgba.width();
                let h = rgba.height();
                images.push((id, rgba.into_raw(), w, h, border));
            }
            Err(e) => {
                tracing::warn!("Failed to load sprite {asset_key}: {e}");
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    // `DefaultPlayerSkin`'s faces: each 8x8 face composited with its hat.
    for (index, texture) in default_skin::TEXTURES.iter().enumerate() {
        let id = SpriteId::DefaultHead(index as u8);
        let face = load_resource_image(resources, &texture[0])
            .map_err(|e| e.to_string())
            .and_then(|img| {
                let rgba = img.to_rgba8();
                extract_face_8x8(rgba.as_raw(), rgba.width(), rgba.height())
                    .ok_or_else(|| format!("too small: {}x{}", rgba.width(), rgba.height()))
            });
        match face {
            Ok(face) => images.push((id, face, 8, 8, 0.0)),
            Err(e) => {
                tracing::warn!("Failed to load default skin {}: {e}", texture[0]);
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    // Locator bar background: pre-tile the 12x5 nine-slice (borders L/R 5,
    // 2px center repeated) to its fixed 182x5 draw size.
    let locator_bg_image = load_resource_image(
        resources,
        &resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_background.png"),
    );
    match locator_bg_image {
        Ok(img) => {
            let rgba = img.to_rgba8();
            if rgba.width() == 12 && rgba.height() == 5 {
                let src = rgba.as_raw();
                let mut out = vec![0u8; 182 * 5 * 4];
                for y in 0..5usize {
                    let row = |x: usize| (y * 12 + x) * 4;
                    let dst_row = y * 182 * 4;
                    out[dst_row..dst_row + 5 * 4].copy_from_slice(&src[row(0)..row(5)]);
                    for rep in 0..86usize {
                        let dst = dst_row + (5 + rep * 2) * 4;
                        out[dst..dst + 2 * 4].copy_from_slice(&src[row(5)..row(7)]);
                    }
                    let dst = dst_row + 177 * 4;
                    out[dst..dst + 5 * 4].copy_from_slice(&src[row(7)..row(12)]);
                }
                images.push((SpriteId::LocatorBarBackground, out, 182, 5, 0.0));
            } else {
                tracing::warn!(
                    "Unexpected locator bar background size: {}x{}",
                    rgba.width(),
                    rgba.height()
                );
                let (w, h) = (rgba.width(), rgba.height());
                images.push((SpriteId::LocatorBarBackground, rgba.into_raw(), w, h, 0.0));
            }
        }
        Err(e) => {
            tracing::warn!("Failed to load locator bar background: {e}");
            images.push((
                SpriteId::LocatorBarBackground,
                vec![255, 0, 255, 255],
                1,
                1,
                0.0,
            ));
        }
    }

    // Locator arrows: each 7x10 strip holds two 7x5 animation frames.
    for (frame0, frame1, asset_key) in [
        (
            SpriteId::LocatorArrowUp0,
            SpriteId::LocatorArrowUp1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_arrow_up.png"),
        ),
        (
            SpriteId::LocatorArrowDown0,
            SpriteId::LocatorArrowDown1,
            resource_id!("minecraft:textures/gui/sprites/hud/locator_bar_arrow_down.png"),
        ),
    ] {
        let frames = match load_resource_image(resources, &asset_key) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                if rgba.width() == 7 && rgba.height() == 10 {
                    let src = rgba.into_raw();
                    let frame_bytes = 7 * 5 * 4;
                    Some((src[..frame_bytes].to_vec(), src[frame_bytes..].to_vec()))
                } else {
                    tracing::warn!(
                        "Unexpected locator arrow size {}x{} for {asset_key}",
                        rgba.width(),
                        rgba.height()
                    );
                    None
                }
            }
            Err(e) => {
                tracing::warn!("Failed to load locator arrow {asset_key}: {e}");
                None
            }
        };
        match frames {
            Some((f0, f1)) => {
                images.push((frame0, f0, 7, 5, 0.0));
                images.push((frame1, f1, 7, 5, 0.0));
            }
            None => {
                for id in [frame0, frame1] {
                    images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
                }
            }
        }
    }

    images.push((SpriteId::Missing, vec![255, 0, 255, 255], 1, 1, 0.0));

    // Container backgrounds live in a 256x256 atlas; crop out the used region
    // from texel `src` (vanilla's blit `u`, `v`).
    for (id, path, src, max_w, max_h) in [
        (
            SpriteId::RecipeBookBackground,
            resource_id!("minecraft:textures/gui/recipe_book.png"),
            (1, 1),
            147,
            166,
        ),
        (
            SpriteId::InventoryBackground,
            resource_id!("minecraft:textures/gui/container/inventory.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CraftingTableBackground,
            resource_id!("minecraft:textures/gui/container/crafting_table.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::FurnaceBackground,
            resource_id!("minecraft:textures/gui/container/furnace.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::BlastFurnaceBackground,
            resource_id!("minecraft:textures/gui/container/blast_furnace.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::SmokerBackground,
            resource_id!("minecraft:textures/gui/container/smoker.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::Generic54Top,
            resource_id!("minecraft:textures/gui/container/generic_54.png"),
            (0, 0),
            INV_TEX_W,
            125,
        ),
        (
            SpriteId::Generic54Bottom,
            resource_id!("minecraft:textures/gui/container/generic_54.png"),
            (0, 126),
            INV_TEX_W,
            96,
        ),
        (
            SpriteId::BeaconBackground,
            resource_id!("minecraft:textures/gui/container/beacon.png"),
            (0, 0),
            230,
            219,
        ),
        (
            SpriteId::ShulkerBoxBackground,
            resource_id!("minecraft:textures/gui/container/shulker_box.png"),
            (0, 0),
            INV_TEX_W,
            167,
        ),
        (
            SpriteId::HopperBackground,
            resource_id!("minecraft:textures/gui/container/hopper.png"),
            (0, 0),
            INV_TEX_W,
            133,
        ),
        (
            SpriteId::DispenserBackground,
            resource_id!("minecraft:textures/gui/container/dispenser.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::BrewingStandBackground,
            resource_id!("minecraft:textures/gui/container/brewing_stand.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CrafterBackground,
            resource_id!("minecraft:textures/gui/container/crafter.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::AnvilBackground,
            resource_id!("minecraft:textures/gui/container/anvil.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::SmithingBackground,
            resource_id!("minecraft:textures/gui/container/smithing.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::StonecutterBackground,
            resource_id!("minecraft:textures/gui/container/stonecutter.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CartographyTableBackground,
            resource_id!("minecraft:textures/gui/container/cartography_table.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::LoomBackground,
            resource_id!("minecraft:textures/gui/container/loom.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::VillagerBackground,
            resource_id!("minecraft:textures/gui/container/villager.png"),
            (0, 0),
            276,
            166,
        ),
        (
            SpriteId::EnchantingTableBackground,
            resource_id!("minecraft:textures/gui/container/enchanting_table.png"),
            (0, 0),
            INV_TEX_W,
            INV_TEX_H,
        ),
        (
            SpriteId::CreativeItemsBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_items.png"),
            (0, 0),
            195,
            136,
        ),
        (
            SpriteId::CreativeSearchBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_item_search.png"),
            (0, 0),
            195,
            136,
        ),
        (
            SpriteId::CreativeInventoryBackground,
            resource_id!("minecraft:textures/gui/container/creative_inventory/tab_inventory.png"),
            (0, 0),
            195,
            136,
        ),
        // Frame 0 of the animated portal strip, stretched full-screen by the
        // portal camera overlay. TODO: animate.
        (
            SpriteId::NetherPortal,
            resource_id!("minecraft:textures/block/nether_portal.png"),
            (0, 0),
            16,
            16,
        ),
    ] {
        match load_resource_image(resources, &path) {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (src_x, src_y) = src;
                let full_w = rgba.width();
                let crop_w = max_w.min(full_w.saturating_sub(src_x));
                let crop_h = max_h.min(rgba.height().saturating_sub(src_y));
                let mut cropped = vec![0u8; (crop_w * crop_h * 4) as usize];
                for y in 0..crop_h {
                    let src_off = (((src_y + y) * full_w + src_x) * 4) as usize;
                    let dst_off = (y * crop_w * 4) as usize;
                    let row_bytes = (crop_w * 4) as usize;
                    cropped[dst_off..dst_off + row_bytes]
                        .copy_from_slice(&rgba.as_raw()[src_off..src_off + row_bytes]);
                }
                images.push((id, cropped, crop_w, crop_h, 0.0));
            }
            Err(e) => {
                tracing::warn!("Failed to load sprite {id:?}: {e}");
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    for (row_idx, row_name) in ["top", "bottom"].iter().enumerate() {
        for (state_idx, state_name) in ["unselected", "selected"].iter().enumerate() {
            for col in 1..=7u32 {
                let id = CREATIVE_TAB_SPRITES[row_idx][state_idx][(col - 1) as usize];
                let asset_key = ResourceId::from_parts("minecraft", &format!(
                    "textures/gui/sprites/container/creative_inventory/tab_{row_name}_{state_name}_{col}.png"
                )).expect("valid creative tab resource ID");
                match load_resource_image(resources, &asset_key) {
                    Ok(img) => {
                        let rgba = img.to_rgba8();
                        let w = rgba.width();
                        let h = rgba.height();
                        images.push((id, rgba.into_raw(), w, h, 0.0));
                    }
                    Err(e) => {
                        tracing::warn!("Failed to load creative tab sprite {asset_key}: {e}");
                        images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
                    }
                }
            }
        }
    }

    // `LogoRenderer` blits only the top 44/64 of minecraft.png and 14/16 of
    // edition.png. Both are supersampled, so crop by fraction; a row-major
    // prefix is contiguous, so it's a truncate.
    for (id, image, logical_h, used_h) in [
        (
            SpriteId::MinecraftLogo,
            load_resource_image(
                resources,
                &resource_id!("minecraft:textures/gui/title/minecraft.png"),
            ),
            64u32,
            44u32,
        ),
        (
            SpriteId::MinecraftEdition,
            load_resource_image(resources, &resource_id!("pomme:gui/title/edition.png")),
            16,
            14,
        ),
        (
            SpriteId::JavaEdition,
            load_resource_image(
                resources,
                &resource_id!("minecraft:textures/gui/title/edition.png"),
            ),
            16,
            14,
        ),
    ] {
        match image {
            Ok(img) => {
                let rgba = img.to_rgba8();
                let (w, h) = (rgba.width(), rgba.height());
                let used = (h * used_h).div_ceil(logical_h).min(h);
                let mut raw = rgba.into_raw();
                raw.truncate((w * used * 4) as usize);
                images.push((id, raw, w, used, 0.0));
            }
            Err(e) => {
                tracing::warn!("Failed to load title sprite {id:?}: {e}");
                images.push((id, vec![255, 0, 255, 255], 1, 1, 0.0));
            }
        }
    }

    if let Some(logo) = pomme_logo {
        images.push((
            SpriteId::PommeLogo,
            logo.as_raw().clone(),
            logo.width(),
            logo.height(),
            0.0,
        ));
    }

    // The Bedrock title draws at 55% of the screen width, 1056 px at 1080p, so
    // 1024 keeps the NEAREST sampler close to 1:1 there.
    const BEDROCK_TITLE_W: u32 = 1024;
    {
        match load_resource_image(resources, &resource_id!("bedrock:title.png")) {
            Ok(img) => {
                let h = (img.height() * BEDROCK_TITLE_W).div_ceil(img.width());
                images.push((
                    SpriteId::BedrockTitle,
                    downscale_straight_alpha(&img.to_rgba8(), BEDROCK_TITLE_W, h).into_raw(),
                    BEDROCK_TITLE_W,
                    h,
                    0.0,
                ));
            }
            Err(e) => tracing::debug!("No Bedrock title yet: {e}"),
        }
        for (id, stem) in BEDROCK_SPRITES {
            let resource_id = bedrock_ui_id(stem, "png");
            match load_resource_image(resources, &resource_id) {
                Ok(img) => {
                    let rgba = img.to_rgba8();
                    let (w, h) = (rgba.width(), rgba.height());
                    images.push((
                        id,
                        rgba.into_raw(),
                        w,
                        h,
                        bedrock_nine_slice(resources, stem),
                    ));
                }
                Err(e) => tracing::debug!("No Bedrock sprite {stem} yet: {e}"),
            }
        }
    }

    let sizes: Vec<(u32, u32)> = images.iter().map(|sprite| (sprite.2, sprite.3)).collect();
    let max_size = util::max_texture_size();
    let (atlas_size, placements, all_fit) = packing::fit_atlas_size(&sizes, SPRITE_PAD, max_size);

    if !all_fit {
        let dropped: Vec<SpriteId> = images
            .iter()
            .zip(&placements)
            .filter(|(_, placement)| placement.is_none())
            .map(|(sprite, _)| sprite.0)
            .collect();
        // Vanilla throws `StitcherException` here and turns it into a crash
        // report. A dropped sprite renders as nothing at all, which is far
        // harder to notice, so shout in release and hard-fail in dev.
        tracing::error!(
            "Sprite atlas overflowed the {max_size}px cap; {} sprites will not \
             render: {dropped:?}",
            dropped.len()
        );
        debug_assert!(all_fit, "sprite atlas dropped {dropped:?}");
    }

    let mut pixels = vec![0u8; util::rgba_len(atlas_size, atlas_size)];
    let mut regions = HashMap::new();
    let inv = 1.0 / atlas_size as f32;

    for ((id, data, w, h, border), placement) in images.iter().zip(&placements) {
        let Some((x, y)) = *placement else { continue };

        blit_image(&mut pixels, atlas_size, data, *w, x, y, *w, *h);

        regions.insert(
            *id,
            SpriteRegion {
                u0: x as f32 * inv,
                v0: y as f32 * inv,
                u1: (x + w) as f32 * inv,
                v1: (y + h) as f32 * inv,
                src_w: *w as f32,
                src_h: *h as f32,
                nine_slice_border: *border,
            },
        );
    }

    tracing::debug!(
        "Sprite atlas: {atlas_size}x{atlas_size} for {} sprites",
        regions.len()
    );

    // `upload_image` copies `atlas_size * atlas_size * 4` bytes regardless of
    // the staging buffer's length, so `pixels` has to stay sized off the packed
    // `atlas_size` above; feeding the upload a size of its own would read past
    // it.
    (
        SpriteAtlas { regions },
        AtlasImage {
            pixels,
            width: atlas_size,
            height: atlas_size,
        },
    )
}

fn load_overlay_rgba(
    resources: &dyn ResourceManager,
    asset_key: &ResourceId,
) -> (Vec<u8>, u32, u32) {
    match load_resource_image(resources, asset_key) {
        Ok(img) => {
            let rgba = img.to_rgba8();
            let (w, h) = (rgba.width(), rgba.height());
            (rgba.into_raw(), w, h)
        }
        Err(e) => {
            tracing::warn!("Failed to load overlay texture {asset_key}: {e}");
            (vec![255, 0, 255, 255], 1, 1)
        }
    }
}

/// The full-screen overlays `build_camera_overlay_texture` composes, in
/// [`OverlayUvs`]' order.
const CAMERA_OVERLAYS: [ResourceId; 3] = [
    resource_id!("minecraft:textures/misc/vignette.png"),
    resource_id!("minecraft:textures/misc/pumpkinblur.png"),
    resource_id!("minecraft:textures/misc/credits_vignette.png"),
];

/// Each full-screen overlay's UV rect in the image
/// `build_camera_overlay_texture` composes.
struct OverlayUvs {
    vignette: [f32; 4],
    pumpkin: [f32; 4],
    credits_vignette: [f32; 4],
}

/// Compose the full-screen overlay textures side by side into one
/// linear-sampled image. Returns the image and each one's UV rect, inset
/// half a texel so filtering never crosses a seam.
fn build_camera_overlay_texture(resources: &dyn ResourceManager) -> (AtlasImage, OverlayUvs) {
    let images = CAMERA_OVERLAYS.map(|id| load_overlay_rgba(resources, &id));
    let w: u32 = images.iter().map(|(_, w, _)| w).sum();
    let h = images.iter().map(|(_, _, h)| *h).max().unwrap_or(1);
    let mut pixels = vec![0u8; (w * h * 4) as usize];
    let (iw, ih) = (w as f32, h as f32);
    let mut x = 0;
    let [vignette, pumpkin, credits_vignette] = images.map(|(image, width, height)| {
        blit_image(&mut pixels, w, &image, width, x, 0, width, height);
        let uv = [
            (x as f32 + 0.5) / iw,
            0.5 / ih,
            ((x + width) as f32 - 0.5) / iw,
            (height as f32 - 0.5) / ih,
        ];
        x += width;
        uv
    });
    (
        AtlasImage {
            pixels,
            width: w,
            height: h,
        },
        OverlayUvs {
            vignette,
            pumpkin,
            credits_vignette,
        },
    )
}

/// The gray (R8) and colored glyph atlases' initial pages, one 1x1 page
/// when there are no fonts. They start undefined: nothing samples a texel
/// before a glyph is stitched into it.
fn create_font_textures(
    device: &rhi::backend::Device,
    fonts: bool,
) -> Result<(TextureResources, TextureResources), String> {
    let (size, gray_layers, color_layers) = if fonts {
        (
            GLYPH_ATLAS_SIZE,
            INITIAL_GRAYSCALE_FONT_LAYERS,
            INITIAL_COLORED_FONT_LAYERS,
        )
    } else {
        (1, 1, 1)
    };
    let mut gray = create_font_texture(
        device,
        &font_texture_desc(
            "mc_font_atlas",
            rhi::TextureFormat::R8Unorm,
            size,
            gray_layers,
        ),
    )?;
    match create_font_texture(
        device,
        &font_texture_desc(
            "mc_font_color_atlas",
            rhi::TextureFormat::Rgba8Unorm,
            size,
            color_layers,
        ),
    ) {
        Ok(color) => Ok((gray, color)),
        Err(error) => {
            destroy_texture_resources(device, &mut gray);
            Err(error)
        }
    }
}

fn create_font_texture(
    device: &rhi::backend::Device,
    desc: &rhi::TextureDesc<'_>,
) -> Result<TextureResources, String> {
    let sampler = rhi::backend::try_create_sampler(device, &rhi::SamplerDesc::NEAREST)?;
    let mut texture = match rhi::backend::Texture::try_new(device, desc) {
        Ok(texture) => TextureResources { sampler, texture },
        Err(error) => {
            sampler.destroy(device);
            return Err(error);
        }
    };
    let handle = texture.texture.handle();
    let ready = device.try_submit(|encoder| {
        encoder.transition_textures(&[pages_transition(
            handle,
            desc.layers,
            rhi::TextureUse::Undefined,
            rhi::TextureUse::ShaderRead,
        )]);
    });
    if let Err(error) = ready {
        destroy_texture_resources(device, &mut texture);
        return Err(error);
    }
    Ok(texture)
}

/// A glyph atlas's first `layers` pages moving from one use to another.
fn pages_transition(
    texture: rhi::backend::TextureHandle,
    layers: u32,
    from: rhi::TextureUse,
    to: rhi::TextureUse,
) -> rhi::backend::TextureTransition {
    rhi::backend::TextureTransition {
        texture,
        range: rhi::TextureRange {
            layers,
            ..rhi::TextureRange::BASE
        },
        from,
        to,
    }
}

/// A glyph atlas array of `size`px pages, copyable so it can grow.
fn font_texture_desc(
    name: &str,
    format: rhi::TextureFormat,
    size: u32,
    layers: u32,
) -> rhi::TextureDesc<'_> {
    rhi::TextureDesc {
        layers,
        format,
        dimension: rhi::TextureViewDimension::D2Array,
        usage: rhi::TextureUsages::COPY_SRC
            | rhi::TextureUsages::COPY_DST
            | rhi::TextureUsages::TEXTURE_BINDING,
        ..util::sampled_texture_desc(name, size, size)
    }
}

/// Replaces a glyph atlas `texture` with one of `desc`, copying its `kept`
/// pages. Arrays grow by doubling, so this rarely runs; it waits for the
/// device and copies on its own submission, freeing the old texture at once.
fn grow_font_texture(
    device: &rhi::backend::Device,
    texture: &mut rhi::backend::Texture,
    desc: &rhi::TextureDesc<'_>,
    kept: u32,
) -> Result<(), String> {
    let grown = rhi::backend::Texture::try_new(device, desc)?;
    device.wait_idle();
    let (old, new) = (texture.handle(), grown.handle());
    let copied = device.try_submit(|encoder| {
        encoder.transition_textures(&[
            pages_transition(
                old,
                kept,
                rhi::TextureUse::ShaderRead,
                rhi::TextureUse::CopySrc,
            ),
            pages_transition(
                new,
                desc.layers,
                rhi::TextureUse::Undefined,
                rhi::TextureUse::CopyDst,
            ),
        ]);
        let size = [desc.width, desc.height];
        encoder.blit(
            old,
            new,
            &rhi::Blit {
                src_level: 0,
                src_size: size,
                dst_level: 0,
                dst_size: size,
                layers: kept,
            },
        );
        encoder.transition_textures(&[pages_transition(
            new,
            desc.layers,
            rhi::TextureUse::CopyDst,
            rhi::TextureUse::ShaderRead,
        )]);
    });
    if let Err(error) = copied {
        grown.destroy(device);
        return Err(error);
    }
    std::mem::replace(texture, grown).destroy(device);
    Ok(())
}

struct TextureResources {
    sampler: rhi::backend::Sampler,
    texture: rhi::backend::Texture,
}

impl TextureResources {
    /// The texture and sampler a menu_overlay.frag slot binds.
    fn slot(&self) -> (rhi::backend::TextureHandle, rhi::backend::Sampler) {
        (self.texture.handle(), self.sampler)
    }
}

fn placeholder_texture(
    device: &rhi::backend::Device,
    label: &str,
    pixel: [u8; 4],
) -> TextureResources {
    TextureResources {
        texture: util::create_sampled_texture(device, label, &pixel, 1, 1),
        sampler: rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST),
    }
}

fn atlas_texture(
    device: &rhi::backend::Device,
    label: &str,
    atlas: &AtlasImage,
) -> rhi::backend::Texture {
    util::create_sampled_texture(device, label, &atlas.pixels, atlas.width, atlas.height)
}

fn destroy_texture_resources(device: &rhi::backend::Device, res: &mut TextureResources) {
    res.sampler.destroy(device);
    std::mem::take(&mut res.texture).destroy(device);
}

/// Packs square RGBA images, each with its key and size, into a grid of `cell`
/// pixel cells, and returns where each key's image landed in it.
fn pack_cells<K: Clone + Eq + std::hash::Hash>(
    images: &[(K, Vec<u8>, u32)],
    cell: u32,
) -> (AtlasImage, HashMap<K, [f32; 4]>) {
    let cols = (images.len() as f32).sqrt().ceil() as u32;
    let rows = (images.len() as u32).div_ceil(cols);
    let (width, height) = (cols * cell, rows * cell);
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let mut regions = HashMap::new();
    for (i, (key, rgba, src_size)) in images.iter().enumerate() {
        let (dx, dy) = (i as u32 % cols * cell, i as u32 / cols * cell);
        for py in 0..cell {
            for px in 0..cell {
                let sx = (px * src_size / cell).min(src_size - 1);
                let sy = (py * src_size / cell).min(src_size - 1);
                let src = util::rgba_offset(sx, sy, *src_size);
                let dst = util::rgba_offset(dx + px, dy + py, width);
                if let Some(pixel) = rgba.get(src..src + 4) {
                    pixels[dst..dst + 4].copy_from_slice(pixel);
                }
            }
        }
        regions.insert(
            key.clone(),
            [
                dx as f32 / width as f32,
                dy as f32 / height as f32,
                (dx + cell) as f32 / width as f32,
                (dy + cell) as f32 / height as f32,
            ],
        );
    }
    let atlas = AtlasImage {
        pixels,
        width,
        height,
    };
    (atlas, regions)
}

#[allow(clippy::too_many_arguments)]
fn blit_image(
    dst: &mut [u8],
    dst_stride: u32,
    src: &[u8],
    src_stride: u32,
    dx: u32,
    dy: u32,
    w: u32,
    h: u32,
) {
    for py in 0..h {
        for px in 0..w {
            let si = util::rgba_offset(px, py, src_stride);
            let di = util::rgba_offset(dx + px, dy + py, dst_stride);
            if si + 4 <= src.len() && di + 4 <= dst.len() {
                dst[di..di + 4].copy_from_slice(&src[si..si + 4]);
            }
        }
    }
}

/// Draw a quad from the string-keyed image atlas (favicons / friend faces),
/// falling back to a sprite-atlas sprite when the key hasn't loaded yet.
#[allow(clippy::too_many_arguments)]
fn push_atlas_image(
    verts: &mut Vec<Vertex>,
    atlas_regions: &std::collections::HashMap<String, [f32; 4]>,
    sprite_atlas: &SpriteAtlas,
    key: &str,
    fallback: SpriteId,
    x: f32,
    y: f32,
    size: f32,
    tint: [f32; 4],
) {
    if let Some([u0, v0, u1, v1]) = atlas_regions.get(key) {
        push_quad(
            verts,
            x,
            y,
            size,
            size,
            *u0,
            *v0,
            *u1,
            *v1,
            tint,
            6.0,
            [size, size],
            0.0,
        );
    } else if let Some(r) = sprite_atlas.regions.get(&fallback) {
        push_quad(
            verts,
            x,
            y,
            size,
            size,
            r.u0,
            r.v0,
            r.u1,
            r.v1,
            tint,
            2.0,
            [size, size],
            0.0,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn push_quad(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    u0: f32,
    v0: f32,
    u1: f32,
    v1: f32,
    color: [f32; 4],
    mode: f32,
    rect_size: [f32; 2],
    corner_radius: f32,
) {
    let positions = [
        [x, y],
        [x + w, y],
        [x, y + h],
        [x + w, y],
        [x + w, y + h],
        [x, y + h],
    ];
    let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v0], [u1, v1], [u0, v1]];
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color,
            mode,
            rect_size,
            corner_radius,
        });
    }
}

fn push_fullscreen_quad(
    verts: &mut Vec<Vertex>,
    w: f32,
    h: f32,
    [u0, v0, u1, v1]: [f32; 4],
    color: [f32; 4],
    mode: f32,
) {
    push_quad(
        verts,
        0.0,
        0.0,
        w,
        h,
        u0,
        v0,
        u1,
        v1,
        color,
        mode,
        [0.0, 0.0],
        0.0,
    );
}

fn push_rect(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color: [f32; 4],
) {
    // `GuiGraphics.fill` is a hard integer quad. Radius 0 must not go through
    // the rounded-rect SDF: that softens every edge and adds a border band,
    // which seams adjacent chat rows and shifts translucent fill opacity.
    let (color, mode) = if radius <= 0.0 {
        (premultiplied(color), 10.0)
    } else {
        (color, 0.0)
    };
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        0.0,
        0.0,
        1.0,
        1.0,
        color,
        mode,
        [w, h],
        radius,
    );
}

/// The premultiplied form mode 10 expects. The rounded-rect mode premultiplies
/// in the shader and converts no gamma, so neither does this.
fn premultiplied([r, g, b, a]: [f32; 4]) -> [f32; 4] {
    [r * a, g * a, b * a, a]
}

#[allow(clippy::too_many_arguments)]
fn push_gradient_rect(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    radius: f32,
    color_top: [f32; 4],
    color_bottom: [f32; 4],
) {
    let positions = [
        [x, y],
        [x + w, y],
        [x, y + h],
        [x + w, y],
        [x + w, y + h],
        [x, y + h],
    ];
    let uvs = [
        [0.0, 0.0],
        [1.0, 0.0],
        [0.0, 1.0],
        [1.0, 0.0],
        [1.0, 1.0],
        [0.0, 1.0],
    ];
    let mut colors = [
        color_top,
        color_top,
        color_bottom,
        color_top,
        color_bottom,
        color_bottom,
    ];
    let mode = if radius <= 0.0 {
        for color in &mut colors {
            *color = premultiplied(*color);
        }
        10.0
    } else {
        0.0
    };
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color: colors[i],
            mode,
            rect_size: [w, h],
            corner_radius: radius,
        });
    }
}

/// Montserrat text from `x`; returns where the pen ends.
fn push_plain_text(
    verts: &mut Vec<Vertex>,
    atlas: &FontAtlas,
    mut x: f32,
    y: f32,
    text: &str,
    scale: f32,
    color: [f32; 4],
) -> f32 {
    let s = scale / RASTER_PX;
    for g in text.chars().filter_map(|ch| atlas.glyphs.get(&ch)) {
        if g.width_px > 0.0 {
            push_quad(
                verts,
                x + g.left_px * s,
                y + g.top_px * s,
                g.width_px * s,
                g.height_px * s,
                g.u0,
                g.v0,
                g.u1,
                g.v1,
                color,
                1.0,
                [0.0, 0.0],
                0.0,
            );
        }
        x += g.advance_px * s;
    }
    x
}

fn plain_text_width(atlas: &FontAtlas, text: &str, scale: f32) -> f32 {
    text.chars()
        .filter_map(|ch| atlas.glyphs.get(&ch))
        .map(|g| g.advance_px * scale / RASTER_PX)
        .sum()
}

fn push_icon_glyph(
    verts: &mut Vec<Vertex>,
    atlas: &FontAtlas,
    cx: f32,
    cy: f32,
    icon: char,
    scale: f32,
    color: [f32; 4],
) {
    let Some(g) = atlas.glyphs.get(&icon) else {
        return;
    };
    let s = scale / RASTER_PX;
    let gw = g.width_px * s;
    let gh = g.height_px * s;
    push_quad(
        verts,
        cx - gw / 2.0,
        cy - gh / 2.0,
        gw,
        gh,
        g.u0,
        g.v0,
        g.u1,
        g.v1,
        color,
        1.0,
        [0.0, 0.0],
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_textured_quad(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    region: &SpriteRegion,
    tint: [f32; 4],
    mode: f32,
) {
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        region.u0,
        region.v0,
        region.u1,
        region.v1,
        tint,
        mode,
        [0.0, 0.0],
        0.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn push_nine_slice(
    verts: &mut Vec<Vertex>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    region: &SpriteRegion,
    border: f32,
    tint: [f32; 4],
) {
    let uv_w = region.u1 - region.u0;
    let uv_h = region.v1 - region.v0;
    let tex_border = if region.nine_slice_border > 0.0 {
        region.nine_slice_border
    } else {
        3.0
    };
    let bu = (tex_border / region.src_w) * uv_w;
    let bv = (tex_border / region.src_h) * uv_h;

    // Snap to integer pixels so NEAREST sampling stays inside the region.
    let x0 = x.round();
    let y0 = y.round();
    let x1 = (x + w).round();
    let y1 = (y + h).round();
    let border = border.round().max(0.0);
    let bx = border.min(((x1 - x0) / 2.0).floor());
    let by = border.min(((y1 - y0) / 2.0).floor());
    let xs = [x0, x0 + bx, x1 - bx, x1];
    let ys = [y0, y0 + by, y1 - by, y1];
    let us = [region.u0, region.u0 + bu, region.u1 - bu, region.u1];
    let vs = [region.v0, region.v0 + bv, region.v1 - bv, region.v1];

    for row in 0..3 {
        for col in 0..3 {
            let qx = xs[col];
            let qy = ys[row];
            let qw = xs[col + 1] - xs[col];
            let qh = ys[row + 1] - ys[row];
            if qw <= 0.0 || qh <= 0.0 {
                continue;
            }
            push_quad(
                verts,
                qx,
                qy,
                qw,
                qh,
                us[col],
                vs[row],
                us[col + 1],
                vs[row + 1],
                tint,
                2.0,
                [0.0, 0.0],
                0.0,
            );
        }
    }
}

/// Vanilla `Font`'s persistent `RandomSource` (LegacyRandomSource), drawn once
/// per obfuscated glyph.
#[derive(Clone, Copy)]
struct ObfuscationRng {
    seed: u64,
}

impl ObfuscationRng {
    const MASK: u64 = (1u64 << 48) - 1;
    const MULTIPLIER: u64 = 25_214_903_917;
    const INCREMENT: u64 = 11;

    fn new(seed: u64) -> Self {
        Self {
            seed: (seed ^ 0x5DEECE66D) & Self::MASK,
        }
    }

    fn next_bits(&mut self, bits: u32) -> u32 {
        self.seed = self
            .seed
            .wrapping_mul(Self::MULTIPLIER)
            .wrapping_add(Self::INCREMENT)
            & Self::MASK;
        (self.seed >> (48 - bits)) as u32
    }

    fn next_int(&mut self, bound: usize) -> usize {
        debug_assert!(bound > 0 && bound <= i32::MAX as usize);
        let bound = bound as u32;
        if bound.is_power_of_two() {
            return (((bound as u64) * (self.next_bits(31) as u64)) >> 31) as usize;
        }
        loop {
            let bits = self.next_bits(31);
            let value = bits % bound;
            if bits.wrapping_sub(value).wrapping_add(bound - 1) < (1 << 31) {
                return value as usize;
            }
        }
    }
}

#[derive(Clone, Copy)]
struct McTextSources<'a> {
    gm: &'a GlyphMap,
    dynamic_regions: &'a std::collections::HashMap<String, [f32; 4]>,
    sprite_atlas: &'a SpriteAtlas,
}

/// The side of the atlas cell an inline object's tile is packed into.
pub const ATLAS_CELL: u32 = 64;

/// Whether the object has a glyph at all: a player head always does, an atlas
/// sprite only in one of the atlases the client stitches
/// (`AtlasManager.KNOWN_ATLASES`).
fn object_has_glyph(object: &InlineObject) -> bool {
    match object {
        InlineObject::Player { .. } => true,
        InlineObject::AtlasSprite { atlas, .. } => crate::ui::object_glyph::is_known_atlas(atlas),
    }
}

#[derive(Clone, Copy)]
struct McTextDraw {
    x: f32,
    y: f32,
    scale: f32,
    drop_shadow: bool,
}

/// Where a tooltip was asked for, in framebuffer pixels.
#[derive(Clone, Copy)]
struct McTooltipDraw {
    x: f32,
    y: f32,
    scale: f32,
    screen_w: f32,
    screen_h: f32,
    widget: Option<TooltipWidget>,
}

/// Which of `WidgetTooltipHolder`'s positioners places a widget's tooltip.
#[derive(Clone, Copy, Debug)]
pub enum TooltipWidget {
    Hovered {
        top: f32,
        height: f32,
    },
    /// Focused from the keyboard and not hovered, at `[x, y, w, h]`.
    Focused([f32; 4]),
}

/// A laid-out tooltip, in framebuffer pixels.
struct TooltipBox {
    text_x: f32,
    text_y: f32,
    /// Background and frame rect, `[x, y, w, h]`.
    bg: [f32; 4],
}

/// The bundle half of a `BundleTooltip` element.
struct BundleImage<'a> {
    title: &'a [TextSpan],
    items: &'a [pomme_item::ItemStack],
    item_icons: &'a [ItemIcon],
    selected: i32,
    weight: crate::ui::bundle::Frac,
    footer: &'a [TooltipLine],
}

/// `DefaultTooltipPositioner`, in gui units.
fn default_tooltip_position(
    cursor: (i32, i32),
    (screen_w, screen_h): (i32, i32),
    (w, h): (i32, i32),
) -> (i32, i32) {
    let (mut x, mut y) = (cursor.0 + 12, cursor.1 - 12);
    if x + w > screen_w {
        x = (x - 24 - w).max(4);
    }
    if y + h + 3 > screen_h {
        y = screen_h - h - 3;
    }
    (x, y)
}

/// `MenuTooltipPositioner` for a widget `height` tall at `top`, in gui units:
/// below the widget, or above it where there is no room below.
fn menu_tooltip_position(
    cursor: (i32, i32),
    (screen_w, screen_h): (i32, i32),
    (w, h): (i32, i32),
    (top, height): (i32, i32),
) -> (i32, i32) {
    let offset = |y: i32, widget_y: i32| {
        let distance = (y - widget_y).abs().min(height) as f32 / height as f32;
        let from = (height - 3) as f32;
        (from + distance * (5.0 - from)).round() as i32
    };
    let mut x = cursor.0 + 12;
    if x + w > screen_w - 5 {
        x = (cursor.0 - 12 - w).max(9);
    }
    let y = cursor.1 + 3;
    let padded_h = h + 3 + 3;
    let bottom = top + height;
    let lowest = bottom + 3 + offset(0, 0);
    let y = if lowest + padded_h <= screen_h - 5 {
        y + offset(y, top)
    } else {
        y - (padded_h + offset(y, bottom))
    };
    (x, y)
}

/// `BelowOrAboveWidgetTooltipPositioner`, in gui units.
fn below_or_above_tooltip_position(
    (screen_w, screen_h): (i32, i32),
    (w, h): (i32, i32),
    [left, top, width, height]: [i32; 4],
) -> (i32, i32) {
    let mut x = left + 3;
    let mut y = top + height + 3 + 1;
    if y + h + 3 > screen_h {
        y = top - h - 3 - 1;
    }
    if x + w > screen_w {
        x = (left + width - w - 3).max(4);
    }
    (x, y)
}

/// The tooltip's positioner then `TooltipRenderUtil.extractTooltipBackground`
/// (PADDING 3, MARGIN 9) around a `content_w` x `content_h` box. Positioning
/// runs in whole gui units of `px` framebuffer pixels, as vanilla's does.
fn tooltip_box(draw: McTooltipDraw, px: f32, content_w: f32, content_h: f32) -> TooltipBox {
    let gui = |v: f32| (v / px).round() as i32;
    // `Window.guiScaledWidth` rounds up; the cursor's gui position truncates.
    let screen = (
        (draw.screen_w / px).ceil() as i32,
        (draw.screen_h / px).ceil() as i32,
    );
    let cursor = ((draw.x / px).floor() as i32, (draw.y / px).floor() as i32);
    let size = (gui(content_w), gui(content_h));
    let (x, y) = match draw.widget {
        Some(TooltipWidget::Hovered { top, height }) => {
            menu_tooltip_position(cursor, screen, size, (gui(top), gui(height)))
        }
        Some(TooltipWidget::Focused(rect)) => {
            below_or_above_tooltip_position(screen, size, rect.map(gui))
        }
        None => default_tooltip_position(cursor, screen, size),
    };
    let (text_x, text_y) = (x as f32 * px, y as f32 * px);
    let inset = (3.0 + 9.0) * px;
    TooltipBox {
        text_x,
        text_y,
        bg: [
            text_x - inset,
            text_y - inset,
            content_w + inset * 2.0,
            content_h + inset * 2.0,
        ],
    }
}

/// `localY += line.getHeight(font) + (i == 0 ? 2 : 0)`: every line after the
/// first sits two pixels lower.
fn tooltip_line_y(text_y: f32, index: usize, line_h: f32, px: f32) -> f32 {
    text_y + index as f32 * line_h + if index > 0 { 2.0 * px } else { 0.0 }
}

/// Advance of an inline object glyph in font pixels (vanilla
/// `PlainTextRenderable` is 8 wide).
fn inline_object_advance(bold: bool) -> f32 {
    8.0 + if bold { 1.0 } else { 0.0 }
}

/// Summed advance of `text` in font pixels.
fn run_advance(
    gm: &GlyphMap,
    text: &str,
    font: Option<&str>,
    bold: bool,
    inline_objects: bool,
) -> f32 {
    let set = gm.font_set(font);
    text.chars()
        .map(|ch| {
            if ch == '\u{fffc}' && inline_objects {
                inline_object_advance(bold)
            } else {
                let glyph = gm.glyph_in(set, ch);
                glyph.advance + if bold { glyph.bold_offset } else { 0.0 }
            }
        })
        .sum()
}

/// An underline or strikethrough quad. Adjacent glyphs' effects that abut
/// with the same colors are merged into one quad.
struct McEffect {
    rect: [f32; 4],
    color: [f32; 4],
    shadow_color: Option<[f32; 4]>,
}

fn add_mc_effect(
    effects: &mut Vec<McEffect>,
    rect: [f32; 4],
    color: [f32; 4],
    shadow_color: Option<[f32; 4]>,
) {
    if let Some(last) = effects.last_mut()
        && last.rect[2] == rect[0]
        && last.rect[1] == rect[1]
        && last.color == color
        && last.shadow_color == shadow_color
    {
        last.rect[2] = rect[2];
        return;
    }
    effects.push(McEffect {
        rect,
        color,
        shadow_color,
    });
}

fn push_mc_text(
    verts: &mut Vec<Vertex>,
    sources: McTextSources<'_>,
    spans: &[TextSpan],
    draw: McTextDraw,
    obfuscation_rng: &mut ObfuscationRng,
    drawn_objects: &mut std::collections::HashMap<String, InlineObject>,
) {
    let McTextDraw {
        x,
        y,
        scale,
        drop_shadow,
    } = draw;
    let McTextSources {
        gm,
        dynamic_regions,
        sprite_atlas,
    } = sources;
    let px_scale = scale / gm.cell_h as f32;

    let mut cx = x;
    let mut cy = y;
    let mut line = 0u32;
    // Vanilla draws every glyph before the effects.
    let mut strikethroughs = Vec::new();
    let mut underlines = Vec::new();

    'spans: for span in spans {
        let mut span_position = 0u64;
        let font = span.font.as_deref();
        let font_set = gm.font_set(font);
        // Vanilla `PreparedTextBuilder.getShadowColor`: an explicit style
        // shadow always draws (alpha scaled by the text's); the default 25%
        // shadow only with drop shadow.
        let shadow_color = match span.shadow_color {
            Some(mut explicit) => {
                explicit[3] *= span.color[3];
                Some(explicit)
            }
            None => drop_shadow.then(|| {
                [
                    span.color[0] * 0.25,
                    span.color[1] * 0.25,
                    span.color[2] * 0.25,
                    span.color[3],
                ]
            }),
        };

        for ch in span.text.chars() {
            if ch == '\n' {
                cx = x;
                line += 1;
                span_position = 0;
                cy = y + line as f32 * (scale + 2.0 * px_scale);
                if line >= 2 {
                    break 'spans;
                }
                continue;
            }

            let effect_x0 = if span_position == 0 {
                cx - px_scale
            } else {
                cx
            };
            span_position = span_position.wrapping_add(1);
            let advance = if ch == '\u{fffc}'
                && let Some(object) = span.inline_object.as_ref()
                && object_has_glyph(object)
            {
                let glyph_w = 8.0 * px_scale;
                let sx = cx.round();
                let sy = (cy - px_scale).round();
                let key = object.atlas_key();
                let fallback = match object {
                    InlineObject::Player { uuid, name, .. } => SpriteId::DefaultHead(
                        default_skin::for_profile(*uuid, name.as_deref()) as u8,
                    ),
                    InlineObject::AtlasSprite { .. } => SpriteId::UnknownServer,
                };
                let mut draw_object = |dx: f32, color: [f32; 4]| {
                    push_atlas_image(
                        verts,
                        dynamic_regions,
                        sprite_atlas,
                        &key,
                        fallback,
                        sx + dx,
                        sy + dx,
                        glyph_w,
                        color,
                    );
                };
                if let Some(shadow_color) = shadow_color {
                    draw_object(px_scale, shadow_color);
                }
                draw_object(0.0, span.color);
                drawn_objects.entry(key).or_insert_with(|| object.clone());
                inline_object_advance(span.bold) * px_scale
            } else {
                let gi = if ch == '\u{fffc}' && span.inline_object.is_some() {
                    // `FontManager.getSpriteFont`: an atlas with no provider
                    // renders the missing-font glyph.
                    gm.missing()
                } else if span.obfuscated && ch != ' ' {
                    let width = gm.glyph_in(font_set, ch).advance.ceil() as i32;
                    gm.random_glyph(width, font_set, |len| obfuscation_rng.next_int(len))
                } else {
                    gm.glyph_in(font_set, ch)
                };
                push_mc_glyph_quads(verts, &gi, [cx, cy], px_scale, span, shadow_color);
                (gi.advance + if span.bold { gi.bold_offset } else { 0.0 }) * px_scale
            };

            if span.strikethrough {
                let rect = [
                    effect_x0,
                    cy + 3.5 * px_scale,
                    cx + advance,
                    cy + 4.5 * px_scale,
                ];
                add_mc_effect(&mut strikethroughs, rect, span.color, shadow_color);
            }
            if span.underline {
                let rect = [
                    effect_x0,
                    cy + 8.0 * px_scale,
                    cx + advance,
                    cy + 9.0 * px_scale,
                ];
                add_mc_effect(&mut underlines, rect, span.color, shadow_color);
            }
            cx += advance;
        }
    }

    for effect in strikethroughs.iter().chain(&underlines) {
        push_mc_effect(verts, effect, px_scale);
    }
}

/// Vanilla `BakedSheetGlyph.renderChar`: the shadow copy, then the glyph, each
/// doubled at the bold offset.
fn push_mc_glyph_quads(
    verts: &mut Vec<Vertex>,
    gi: &GlyphInfo,
    origin: [f32; 2],
    px_scale: f32,
    span: &TextSpan,
    shadow_color: Option<[f32; 4]>,
) {
    if gi.pixel_w == 0 || gi.pixel_h == 0 {
        return;
    }
    // `BakedSheetGlyph.render` shears each edge by 1 - 0.25 * its y.
    let shear = if span.italic {
        [
            (1.0 - 0.25 * gi.top) * px_scale,
            (1.0 - 0.25 * (gi.top + gi.draw_h)) * px_scale,
        ]
    } else {
        [0.0, 0.0]
    };
    let quad = GlyphQuad {
        w: (gi.draw_w * px_scale).round(),
        h: (gi.draw_h * px_scale).round(),
        layer: gi.atlas_layer,
        uv: gi.uv_bounds(),
        colored: gi.colored,
        shear,
    };
    let sx = (origin[0] + gi.left * px_scale).round();
    let sy = (origin[1] + gi.top * px_scale).round();
    let bold = span.bold.then_some(gi.bold_offset * px_scale);
    let mut draw = |offset: f32, color: [f32; 4]| {
        push_mc_glyph(verts, &quad, sx + offset, sy + offset, color);
        if let Some(bold) = bold {
            push_mc_glyph(verts, &quad, sx + offset + bold, sy + offset, color);
        }
    };
    if let Some(shadow_color) = shadow_color {
        draw(gi.shadow_offset * px_scale, shadow_color);
    }
    draw(0.0, span.color);
}

fn push_mc_effect(verts: &mut Vec<Vertex>, effect: &McEffect, shadow_offset: f32) {
    let [x0, y0, x1, y1] = effect.rect;
    let (w, h) = (x1 - x0, y1 - y0);
    if w <= 0.0 || h <= 0.0 {
        return;
    }
    if let Some(shadow_color) = effect.shadow_color {
        push_mc_fill(
            verts,
            x0 + shadow_offset,
            y0 + shadow_offset,
            w,
            h,
            shadow_color,
        );
    }
    push_mc_fill(verts, x0, y0, w, h, effect.color);
}

/// A hard-edged effect quad: the same fill `push_rect` emits at radius 0.
fn push_mc_fill(verts: &mut Vec<Vertex>, x: f32, y: f32, w: f32, h: f32, color: [f32; 4]) {
    push_quad(
        verts,
        x,
        y,
        w,
        h,
        0.0,
        0.0,
        1.0,
        1.0,
        premultiplied(color),
        10.0,
        [0.0, 0.0],
        0.0,
    );
}

#[derive(Clone, Copy)]
struct GlyphQuad {
    w: f32,
    h: f32,
    layer: u32,
    uv: [f32; 4],
    colored: bool,
    /// Italic x offset of the top and bottom edges.
    shear: [f32; 2],
}

fn push_mc_glyph(verts: &mut Vec<Vertex>, quad: &GlyphQuad, x: f32, y: f32, color: [f32; 4]) {
    let GlyphQuad {
        w,
        h,
        layer,
        uv: [u0, v0, u1, v1],
        colored,
        shear: [top, bottom],
    } = *quad;
    let positions = [
        [x + top, y],
        [x + w + top, y],
        [x + bottom, y + h],
        [x + w + top, y],
        [x + w + bottom, y + h],
        [x + bottom, y + h],
    ];
    let uvs = [[u0, v0], [u1, v0], [u0, v1], [u1, v0], [u1, v1], [u0, v1]];
    for i in 0..6 {
        verts.push(Vertex {
            pos: positions[i],
            uv: uvs[i],
            color,
            mode: if colored { 4.25 } else { 4.0 },
            rect_size: [layer as f32, 0.0],
            corner_radius: 0.0,
        });
    }
}

const VERTEX_BUFFERS: [rhi::VertexBufferLayout<'static>; 1] = [rhi::vertex_buffer!(
    Vertex,
    [Float32x2, Float32x2, Float32x4, Float32, Float32x2, Float32]
)];

/// The overlay pipeline for each [`OverlayBlend`], in its order.
fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 3] {
    OverlayBlend::ALL.map(|blend| {
        let desc = rhi::RenderPipelineDesc {
            blend: Some(blend.state()),
            ..rhi::RenderPipelineDesc::new(
                "menu overlay",
                shader::include_shader!("menu_overlay.vert"),
                shader::include_shader!("menu_overlay.frag"),
                &VERTEX_BUFFERS,
            )
        };
        rhi::backend::create_render_pipeline(device, targets, layout, &desc)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tooltip at gui scale 1, where one gui unit is one framebuffer pixel.
    fn unscaled_tooltip(x: f32, y: f32) -> McTooltipDraw {
        McTooltipDraw {
            x,
            y,
            scale: 8.0,
            screen_w: 1000.0,
            screen_h: 1000.0,
            widget: None,
        }
    }

    #[test]
    fn tooltip_box_insets_by_the_padding_and_margin() {
        let layout = tooltip_box(unscaled_tooltip(100.0, 100.0), 1.0, 40.0, 8.0);
        assert_eq!(layout.text_x, 112.0);
        assert_eq!(layout.text_y, 88.0);
        assert_eq!(layout.bg, [100.0, 76.0, 64.0, 32.0]);
    }

    #[test]
    fn tooltip_flips_left_from_the_offset_position() {
        // `DefaultTooltipPositioner`: `x + 12`, then `max(x - 24 - w, 4)`.
        let flipped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 40.0, 8.0);
        assert_eq!(flipped.text_x, 990.0 + 12.0 - 24.0 - 40.0);
        let clamped = tooltip_box(unscaled_tooltip(990.0, 100.0), 1.0, 995.0, 8.0);
        assert_eq!(clamped.text_x, 4.0);
    }

    #[test]
    fn tooltip_positions_in_whole_gui_units() {
        // At gui scale 3 the 12-unit offset is 36px, from the truncated cursor.
        let draw = McTooltipDraw {
            scale: 24.0,
            ..unscaled_tooltip(100.0, 100.0)
        };
        let layout = tooltip_box(draw, 3.0, 120.0, 24.0);
        assert_eq!((layout.text_x, layout.text_y), (99.0 + 36.0, 99.0 - 36.0));
    }

    #[test]
    fn a_widget_tooltip_sits_below_the_widget() {
        let draw = McTooltipDraw {
            widget: Some(TooltipWidget::Hovered {
                top: 40.0,
                height: 20.0,
            }),
            ..unscaled_tooltip(100.0, 50.0)
        };
        let layout = tooltip_box(draw, 1.0, 40.0, 8.0);
        assert_eq!((layout.text_x, layout.text_y), (112.0, 62.0));
    }

    #[test]
    fn a_widget_tooltip_goes_above_a_widget_near_the_bottom() {
        let position = menu_tooltip_position((100, 80), (1000, 100), (40, 8), (70, 20));
        assert_eq!(position, (112, 56));
    }

    #[test]
    fn a_focused_widget_tooltip_sits_under_or_over_its_widget() {
        let at = |rect| below_or_above_tooltip_position((200, 100), (40, 8), rect);
        assert_eq!(at([20, 30, 22, 22]), (23, 56));
        assert_eq!(at([180, 76, 20, 20]), (157, 64));
    }

    #[test]
    fn a_widget_tooltip_flips_left_of_the_cursor_at_the_right_edge() {
        let position = menu_tooltip_position((990, 50), (1000, 1000), (40, 8), (40, 20));
        assert_eq!(position.0, 990 - 12 - 40);
    }

    #[test]
    fn tooltip_lines_after_the_first_drop_two_pixels() {
        let y = |i| tooltip_line_y(88.0, i, 10.0, 1.0);
        assert_eq!([y(0), y(1), y(2)], [88.0, 100.0, 110.0]);
    }

    #[test]
    fn radius_zero_rects_are_hard_premultiplied_quads() {
        let mut verts = Vec::new();
        push_rect(&mut verts, 0.0, 0.0, 10.0, 10.0, 0.0, [1.0, 0.0, 0.0, 0.5]);
        assert_eq!(verts[0].mode, 10.0);
        assert_eq!(verts[0].color, [0.5, 0.0, 0.0, 0.5]);

        let mut rounded = Vec::new();
        push_rect(
            &mut rounded,
            0.0,
            0.0,
            10.0,
            10.0,
            4.0,
            [1.0, 0.0, 0.0, 0.5],
        );
        assert_eq!(rounded[0].mode, 0.0);
        assert_eq!(rounded[0].color, [1.0, 0.0, 0.0, 0.5]);
    }

    #[test]
    fn abutting_effects_merge_into_one_quad() {
        let mut effects = Vec::new();
        add_mc_effect(&mut effects, [0.0, 8.0, 6.0, 9.0], [1.0; 4], None);
        add_mc_effect(&mut effects, [6.0, 8.0, 12.0, 9.0], [1.0; 4], None);
        add_mc_effect(&mut effects, [12.0, 8.0, 18.0, 9.0], [0.5; 4], None);
        assert_eq!(effects.len(), 2);
        assert_eq!(effects[0].rect, [0.0, 8.0, 12.0, 9.0]);
    }

    #[test]
    fn italic_shear_matches_baked_sheet_glyph() {
        // An ASCII glyph spans y 0..8: vanilla shears the top edge by +1 and
        // the bottom by -1.
        let glyph = GlyphInfo {
            atlas_layer: 0,
            colored: false,
            atlas_x: 0,
            atlas_y: 0,
            pixel_w: 5,
            pixel_h: 8,
            draw_w: 5.0,
            draw_h: 8.0,
            left: 0.0,
            top: 0.0,
            advance: 6.0,
            bold_offset: 1.0,
            shadow_offset: 1.0,
        };
        let mut span = TextSpan::new("A".into(), [1.0; 4]);
        span.italic = true;
        let mut verts = Vec::new();
        push_mc_glyph_quads(&mut verts, &glyph, [0.0, 0.0], 1.0, &span, None);
        assert_eq!(verts.len(), 6);
        assert_eq!(verts[0].pos, [1.0, 0.0]);
        assert_eq!(verts[2].pos, [-1.0, 8.0]);
    }

    #[test]
    fn obfuscation_rng_matches_java_random_bounded_sequence() {
        let mut rng = ObfuscationRng::new(0);
        let got: Vec<usize> = (0..10).map(|_| rng.next_int(1000)).collect();
        assert_eq!(got, [360, 948, 29, 447, 515, 53, 491, 761, 719, 854]);

        let mut rng = ObfuscationRng::new(0);
        let got: Vec<usize> = (0..10).map(|_| rng.next_int(16)).collect();
        assert_eq!(got, [11, 13, 3, 9, 10, 4, 8, 1, 9, 12]);
    }

    #[test]
    fn bedrock_nine_slice_reads_the_number_form_only() {
        let dir = std::env::temp_dir().join(format!("pomme-nine-slice-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("assets/bedrock")).unwrap();
        for (stem, json) in [
            ("number", r#"{ "nineslice_size": 2, "base_size": [4, 4] }"#),
            ("array", r#"{ "nineslice_size": [1, 2, 1, 2] }"#),
        ] {
            std::fs::write(
                dir.join("assets/bedrock").join(format!("{stem}.json")),
                json,
            )
            .unwrap();
        }
        let resources = crate::test_util::test_resources(std::slice::from_ref(&dir));
        assert_eq!(bedrock_nine_slice(&resources, "number"), 2.0);
        assert_eq!(bedrock_nine_slice(&resources, "array"), 0.0);
        assert_eq!(bedrock_nine_slice(&resources, "missing"), 0.0);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn downscale_keeps_colour_out_of_the_transparent_border() {
        // Opaque white against the transparent black an anti-aliased sprite
        // sits on; filtering straight alpha would leave the edge texels grey.
        let mut src = image::RgbaImage::new(16, 16);
        for (x, _, px) in src.enumerate_pixels_mut() {
            *px = if x < 8 {
                image::Rgba([255, 255, 255, 255])
            } else {
                image::Rgba([0, 0, 0, 0])
            };
        }

        let out = downscale_straight_alpha(&src, 4, 4);
        assert!(out.pixels().any(|px| px[3] > 0 && px[3] < 255));
        for px in out.pixels().filter(|px| px[3] > 0) {
            assert_eq!([px[0], px[1], px[2]], [255, 255, 255], "alpha {}", px[3]);
        }
    }
}
