use std::cell::RefCell;
use std::collections::hash_map::Entry;
use std::collections::{HashMap, HashSet};
#[cfg(feature = "ttf-fonts")]
use std::ffi::CStr;
use std::io::{BufRead, BufReader, Cursor};
#[cfg(feature = "ttf-fonts")]
use std::os::raw::c_char;
#[cfg(feature = "ttf-fonts")]
use std::ptr;

use serde_json::{Map, Value};

use crate::assets::AssetId;
use crate::resources::{ResourceContent, ResourceId, ResourceManager};

#[cfg(feature = "ttf-fonts")]
unsafe extern "C" {
    fn FT_Get_Font_Format(face: freetype::ffi::FT_Face) -> *const c_char;
    fn FT_Library_Version(
        library: freetype::ffi::FT_Library,
        major: *mut freetype::ffi::FT_Int,
        minor: *mut freetype::ffi::FT_Int,
        patch: *mut freetype::ffi::FT_Int,
    );
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct FontOptions {
    pub uniform: bool,
    pub japanese_variants: bool,
}

#[derive(Clone, Copy)]
pub(crate) struct FontSources<'a> {
    pub resources: &'a dyn ResourceManager,
    pub options: FontOptions,
}

impl FontSources<'_> {
    fn resolve(&self, id: &ResourceId) -> Result<ResourceContent, String> {
        self.resources
            .get_resource(id)
            .map_err(|error| error.to_string())?
            .map(|resource| resource.content().clone())
            .ok_or_else(|| format!("missing resource {id}"))
    }
}

#[derive(Clone, Copy, Debug)]
struct GlyphMetrics {
    advance: f32,
    bold_offset: f32,
}

impl GlyphMetrics {
    /// Vanilla `FontSet.hasFishyAdvance`.
    fn fishy(self) -> bool {
        let fishy = |advance: f32| !(0.0..=32.0).contains(&advance);
        fishy(self.advance) || fishy(self.advance + self.bold_offset)
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct GlyphInfo {
    /// Pixel rectangle in the glyph atlas.
    pub atlas_layer: u32,
    pub colored: bool,
    pub atlas_x: u32,
    pub atlas_y: u32,
    pub pixel_w: u32,
    pub pixel_h: u32,
    /// Glyph geometry in font pixels.
    pub draw_w: f32,
    pub draw_h: f32,
    pub left: f32,
    pub top: f32,
    pub advance: f32,
    pub bold_offset: f32,
    pub shadow_offset: f32,
}

impl GlyphInfo {
    fn metrics(&self) -> GlyphMetrics {
        GlyphMetrics {
            advance: self.advance,
            bold_offset: self.bold_offset,
        }
    }

    /// The glyph's atlas UVs, nudged 0.01 texel inward like vanilla
    /// `FontTexture.add`, so sampling never reaches a neighbour's texels.
    pub(crate) fn uv_bounds(&self) -> [f32; 4] {
        const NUDGE: f32 = 0.01;
        let size = GLYPH_ATLAS_SIZE as f32;
        [
            (self.atlas_x as f32 + NUDGE) / size,
            (self.atlas_y as f32 + NUDGE) / size,
            ((self.atlas_x + self.pixel_w) as f32 - NUDGE) / size,
            ((self.atlas_y + self.pixel_h) as f32 - NUDGE) / size,
        ]
    }
}

/// A stitched glyph's pixels waiting for the GPU: `width` x `height` texels,
/// tightly packed at `offset` in [`GlyphMap::pending_uploads`]' bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct GlyphUpload {
    pub colored: bool,
    pub layer: u32,
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub offset: usize,
}

impl GlyphUpload {
    /// The pixels' size in bytes, rows tightly packed.
    fn len(&self) -> usize {
        let bytes_per_pixel = if self.colored { 4 } else { 1 };
        self.width as usize * self.height as usize * bytes_per_pixel
    }

    /// Whether its page is in a GPU array of `layers` pages, grayscale then
    /// colour.
    pub(crate) fn fits(&self, layers: [u32; 2]) -> bool {
        self.layer < layers[usize::from(self.colored)]
    }
}

#[derive(Clone)]
struct UnihexGlyph {
    ch: char,
    rows: [u32; 16],
    left: u8,
    right: u8,
}

impl UnihexGlyph {
    fn pixel_width(&self) -> u32 {
        u32::from(self.right - self.left + 1)
    }

    /// Vanilla `UnihexProvider.Glyph.info`: half-size pixels, the advance's
    /// half rounded down.
    fn metrics(&self) -> GlyphMetrics {
        GlyphMetrics {
            advance: (self.pixel_width() / 2 + 1) as f32,
            bold_offset: 0.5,
        }
    }
}

/// Vanilla `FontTexture.SIZE`: glyphs are stitched lazily into 256px pages, and
/// any glyph larger than one page can't be stitched and renders as MISSING.
pub const GLYPH_ATLAS_SIZE: u32 = 256;
/// Caps the atlas memory: 512 gray pages are 32 MiB, 128 colored pages 32 MiB.
const MAX_GRAYSCALE_FONT_LAYERS: u32 = 512;
const MAX_COLORED_FONT_LAYERS: u32 = 128;
const DEFAULT_FONT: &str = "minecraft:default";
const MAX_FONT_DEFINITION_BYTES: usize = 4 * 1024 * 1024;
#[cfg(feature = "ttf-fonts")]
const MAX_TTF_BYTES: usize = 64 * 1024 * 1024;
#[cfg(feature = "ttf-fonts")]
const MIN_PACK_FREETYPE_VERSION: (i32, i32, i32) = (2, 15, 0);
const MAX_BITMAP_FILE_BYTES: usize = 32 * 1024 * 1024;
const MAX_BITMAP_DECODED_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNIHEX_ZIP_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNIHEX_ZIP_ENTRIES: usize = 256;
const MAX_UNIHEX_ENTRY_BYTES: u64 = 16 * 1024 * 1024;
const MAX_UNIHEX_TOTAL_BYTES: u64 = 64 * 1024 * 1024;
const MAX_UNIHEX_LINE_BYTES: usize = 512;
const MAX_PROVIDER_GLYPHS: usize = 262_144;

fn read_file_bounded(
    content: &ResourceContent,
    max_bytes: usize,
    kind: &str,
) -> Result<Vec<u8>, String> {
    content
        .read_bytes(max_bytes)
        .map_err(|error| format!("failed to read {kind}: {error}"))
}

fn read_text_file_bounded(
    content: &ResourceContent,
    max_bytes: usize,
    kind: &str,
) -> Result<String, String> {
    String::from_utf8(read_file_bounded(content, max_bytes, kind)?)
        .map_err(|error| format!("{kind} {} is not valid UTF-8: {error}", content.id()))
}

fn decoded_rgba_bytes(width: u32, height: u32) -> Option<u64> {
    u64::from(width)
        .checked_mul(u64::from(height))
        .and_then(|pixels| pixels.checked_mul(4))
}

fn validate_unihex_archive_header(zip_bytes: u64, entry_count: usize) -> Result<(), String> {
    if zip_bytes > MAX_UNIHEX_ZIP_BYTES {
        return Err(format!(
            "Unihex archive is {zip_bytes} bytes, exceeding the {MAX_UNIHEX_ZIP_BYTES}-byte limit"
        ));
    }
    if entry_count > MAX_UNIHEX_ZIP_ENTRIES {
        return Err(format!(
            "Unihex archive contains {entry_count} entries, exceeding the {MAX_UNIHEX_ZIP_ENTRIES}-entry limit"
        ));
    }
    Ok(())
}

fn read_unihex_line_bounded<R: BufRead>(
    reader: &mut R,
    line: &mut Vec<u8>,
    entry_name: &str,
    line_number: usize,
    actual_entry_bytes: &mut u64,
    actual_total_bytes: &mut u64,
) -> Result<usize, String> {
    line.clear();
    loop {
        let available = reader
            .fill_buf()
            .map_err(|error| format!("failed reading Unihex member {entry_name}: {error}"))?;
        if available.is_empty() {
            return Ok(line.len());
        }
        let take = available
            .iter()
            .position(|&byte| byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        let next_len = line
            .len()
            .checked_add(take)
            .ok_or_else(|| "Unihex line length overflow".to_owned())?;
        if next_len > MAX_UNIHEX_LINE_BYTES {
            return Err(format!(
                "Unihex member {entry_name} line {line_number} exceeds {MAX_UNIHEX_LINE_BYTES} bytes"
            ));
        }
        let take_u64 = take as u64;
        let next_entry = actual_entry_bytes
            .checked_add(take_u64)
            .ok_or_else(|| "Unihex member byte count overflow".to_owned())?;
        let next_total = actual_total_bytes
            .checked_add(take_u64)
            .ok_or_else(|| "Unihex total byte count overflow".to_owned())?;
        if next_entry > MAX_UNIHEX_ENTRY_BYTES || next_total > MAX_UNIHEX_TOTAL_BYTES {
            return Err(format!(
                "Unihex decompressed data exceeds configured byte budget in {entry_name}"
            ));
        }
        line.extend_from_slice(&available[..take]);
        let has_newline = available[take - 1] == b'\n';
        reader.consume(take);
        *actual_entry_bytes = next_entry;
        *actual_total_bytes = next_total;
        if has_newline {
            return Ok(line.len());
        }
    }
}

fn load_bitmap_image_bounded(path: &ResourceContent) -> Result<image::DynamicImage, String> {
    let bytes = read_file_bounded(path, MAX_BITMAP_FILE_BYTES, "bitmap font texture")?;
    let reader = image::ImageReader::new(Cursor::new(bytes.as_slice()))
        .with_guessed_format()
        .map_err(|error| format!("failed to identify bitmap font {}: {error}", path.id()))?;
    let (width, height) = reader.into_dimensions().map_err(|error| {
        format!(
            "failed to read bitmap font dimensions {}: {error}",
            path.id()
        )
    })?;
    let decoded_bytes = decoded_rgba_bytes(width, height)
        .ok_or_else(|| format!("bitmap font {} dimensions overflow", path.id()))?;
    if decoded_bytes > MAX_BITMAP_DECODED_BYTES {
        return Err(format!(
            "bitmap font {} would decode to {decoded_bytes} bytes, exceeding the {MAX_BITMAP_DECODED_BYTES}-byte limit",
            path.id()
        ));
    }
    crate::assets::load_image_bytes(&bytes)
        .map_err(|error| format!("failed to decode bitmap font {}: {error}", path.id()))
}

#[derive(Clone, Copy)]
struct AtlasPacker {
    x: u32,
    y: u32,
    row_height: u32,
    layer: u32,
}

impl AtlasPacker {
    fn new() -> Self {
        Self {
            x: 0,
            y: 0,
            row_height: 0,
            layer: 0,
        }
    }

    /// Where a glyph no larger than a page goes, or `None` past
    /// `max_layers`.
    fn place(&mut self, width: u32, height: u32, max_layers: u32) -> Option<(u32, u32, u32)> {
        // Compute the candidate position first so an out-of-budget glyph never
        // corrupts packer state for subsequent smaller glyphs.
        let mut next = *self;
        if next.x + width > GLYPH_ATLAS_SIZE {
            next.new_row();
        }
        if next.y + height > GLYPH_ATLAS_SIZE {
            next.layer += 1;
            next.x = 0;
            next.y = 0;
            next.row_height = 0;
        }
        if next.layer >= max_layers {
            return None;
        }
        let position = (next.layer, next.x, next.y);
        next.x += width;
        next.row_height = next.row_height.max(height);
        *self = next;
        Some(position)
    }

    fn new_row(&mut self) {
        if self.x != 0 {
            self.x = 0;
            self.y += self.row_height;
            self.row_height = 0;
        }
    }

    fn layers(&self) -> u32 {
        self.layer + 1
    }
}

struct AtlasBuilder {
    packer: AtlasPacker,
    max_layers: u32,
    warned_full: bool,
}

impl AtlasBuilder {
    fn new(max_layers: u32) -> Self {
        Self {
            packer: AtlasPacker::new(),
            max_layers,
            warned_full: false,
        }
    }

    /// Where a `width` x `height` glyph goes, or `None` when it's larger
    /// than a page (`FontTexture.add`) or, warned once, every page is full.
    fn place(&mut self, width: u32, height: u32) -> Option<(u32, u32, u32)> {
        if width > GLYPH_ATLAS_SIZE || height > GLYPH_ATLAS_SIZE {
            return None;
        }
        let position = self.packer.place(width, height, self.max_layers);
        if position.is_none() && !std::mem::replace(&mut self.warned_full, true) {
            tracing::warn!(
                "font atlas exceeds {} layers; glyphs that don't fit render as missing",
                self.max_layers
            );
        }
        position
    }
}

/// The gray (R8) and colored (RGBA) glyph atlases.
struct Atlases {
    gray: AtlasBuilder,
    color: AtlasBuilder,
}

impl Atlases {
    fn get(&self, colored: bool) -> &AtlasBuilder {
        if colored { &self.color } else { &self.gray }
    }

    fn get_mut(&mut self, colored: bool) -> &mut AtlasBuilder {
        if colored {
            &mut self.color
        } else {
            &mut self.gray
        }
    }

    fn new(device_layer_limit: u32) -> Self {
        let limit = device_layer_limit.max(1);
        Self {
            gray: AtlasBuilder::new(MAX_GRAYSCALE_FONT_LAYERS.min(limit)),
            color: AtlasBuilder::new(MAX_COLORED_FONT_LAYERS.min(limit)),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct FontFilter {
    uniform: Option<bool>,
    japanese_variants: Option<bool>,
}

impl FontFilter {
    fn from_json(value: Option<&serde_json::Value>) -> Self {
        let Some(map) = value.and_then(serde_json::Value::as_object) else {
            return Self::default();
        };
        Self {
            uniform: map.get("uniform").and_then(serde_json::Value::as_bool),
            japanese_variants: map.get("jp").and_then(serde_json::Value::as_bool),
        }
    }

    /// Vanilla FontOption.Filter#merge: the outer/reference filter overrides
    /// the same option on the referenced provider.
    fn merge(self, inner: Self) -> Self {
        Self {
            uniform: self.uniform.or(inner.uniform),
            japanese_variants: self.japanese_variants.or(inner.japanese_variants),
        }
    }

    fn active(self, options: FontOptions) -> bool {
        self.uniform
            .is_none_or(|required| required == options.uniform)
            && self
                .japanese_variants
                .is_none_or(|required| required == options.japanese_variants)
    }
}

/// A bitmap provider's decoded sheet, kept like vanilla `BitmapProvider`'s
/// image to stitch cells from.
struct BitmapSheet {
    image: image::RgbaImage,
    pixel_w: u32,
    pixel_h: u32,
    draw_w: f32,
    draw_h: f32,
    top: f32,
}

#[cfg(feature = "ttf-fonts")]
struct TtfFont {
    face: freetype::Face,
    oversample: f32,
}

enum ProviderBacking {
    None,
    Bitmap(BitmapSheet),
    Unihex(Vec<UnihexGlyph>),
    #[cfg(feature = "ttf-fonts")]
    Ttf(TtfFont),
}

#[derive(Clone, Copy)]
enum LazyGlyph {
    Bitmap {
        col: u32,
        row: u32,
    },
    Unihex(usize),
    #[cfg(feature = "ttf-fonts")]
    Ttf {
        glyph_index: u32,
        width: u32,
        height: u32,
        left: f32,
        top: f32,
    },
}

#[derive(Clone, Copy)]
enum ProviderGlyphSource {
    Ready(GlyphInfo),
    Lazy(LazyGlyph),
}

#[derive(Clone, Copy)]
struct ProviderGlyph {
    metrics: GlyphMetrics,
    source: ProviderGlyphSource,
}

impl ProviderGlyph {
    fn ready(info: GlyphInfo) -> Self {
        Self {
            metrics: info.metrics(),
            source: ProviderGlyphSource::Ready(info),
        }
    }
}

struct LoadedProvider {
    glyphs: HashMap<char, ProviderGlyph>,
    backing: ProviderBacking,
}

enum UnresolvedProvider {
    Loaded {
        provider_id: usize,
        filter: FontFilter,
    },
    Reference {
        id: String,
        filter: FontFilter,
    },
    Invalid(String),
}

#[derive(Clone, Copy)]
struct ResolvedProvider {
    provider_id: usize,
    filter: FontFilter,
}

pub(crate) struct FontSetData {
    /// The provider of each codepoint's first glyph.
    glyphs: HashMap<char, usize>,
    /// Vanilla `SelectedGlyphs.nonFishy` for codepoints whose first glyph has
    /// a fishy advance: the provider of the first later non-fishy glyph, or
    /// MISSING (`None`).
    non_fishy: HashMap<char, Option<usize>>,
    /// Vanilla `FontSet.glyphsByWidth`.
    obfuscation_glyphs: HashMap<i32, Vec<char>>,
    /// Vanilla `FontSet.glyphCache`: the glyphs drawn or measured so far.
    cache: RefCell<HashMap<char, GlyphInfo>>,
}

/// The atlas pages glyphs are stitched into on first use, and their pixels
/// still to upload.
struct GlyphStore {
    atlases: Atlases,
    /// Stitched glyphs by provider and codepoint, so the font sets that
    /// reference a provider share its atlas rects.
    baked: HashMap<(usize, char), GlyphInfo>,
    upload_bytes: Vec<u8>,
    uploads: Vec<GlyphUpload>,
}

impl GlyphStore {
    fn new(device_layer_limit: u32) -> Self {
        Self {
            atlases: Atlases::new(device_layer_limit),
            baked: HashMap::new(),
            upload_bytes: Vec::new(),
            uploads: Vec::new(),
        }
    }

    /// Places a `width` x `height` glyph and queues its pixels, which `write`
    /// fills with rows tightly packed. `None` when the atlas is full.
    fn stitch(
        &mut self,
        colored: bool,
        width: u32,
        height: u32,
        write: impl FnOnce(&mut [u8]),
    ) -> Option<(u32, u32, u32)> {
        let (layer, x, y) = self.atlases.get_mut(colored).place(width, height)?;
        let upload = GlyphUpload {
            colored,
            layer,
            x,
            y,
            width,
            height,
            offset: aligned_end(&self.upload_bytes),
        };
        self.upload_bytes.resize(upload.offset + upload.len(), 0);
        write(&mut self.upload_bytes[upload.offset..]);
        self.uploads.push(upload);
        Some((layer, x, y))
    }

    /// Vanilla `UnbakedGlyph.bake`: stitches a lazy glyph from its provider's
    /// `backing`, or `None` when it can't be, which renders MISSING.
    #[cfg_attr(not(feature = "ttf-fonts"), allow(unused_variables))]
    fn bake(
        &mut self,
        backing: &ProviderBacking,
        ch: char,
        lazy: LazyGlyph,
        advance: f32,
    ) -> Option<GlyphInfo> {
        match (lazy, backing) {
            (LazyGlyph::Bitmap { col, row }, ProviderBacking::Bitmap(sheet)) => {
                let (width, height) = (sheet.pixel_w, sheet.pixel_h);
                let source = (col * width, row * height, width, height);
                let (atlas_layer, atlas_x, atlas_y) = self.stitch(true, width, height, |dst| {
                    blit_bitmap_cell_rgba(dst, &sheet.image, source);
                })?;
                Some(GlyphInfo {
                    atlas_layer,
                    colored: true,
                    atlas_x,
                    atlas_y,
                    pixel_w: width,
                    pixel_h: height,
                    draw_w: sheet.draw_w,
                    draw_h: sheet.draw_h,
                    left: 0.0,
                    top: sheet.top,
                    advance,
                    bold_offset: 1.0,
                    shadow_offset: 1.0,
                })
            }
            (LazyGlyph::Unihex(index), ProviderBacking::Unihex(glyphs)) => {
                let glyph = &glyphs[index];
                let placement = self.stitch(false, glyph.pixel_width(), 16, |dst| {
                    blit_unihex_glyph(dst, glyph);
                })?;
                Some(unihex_glyph_info(placement, glyph))
            }
            #[cfg(feature = "ttf-fonts")]
            (
                LazyGlyph::Ttf {
                    glyph_index,
                    width,
                    height,
                    left,
                    top,
                },
                ProviderBacking::Ttf(ttf),
            ) => {
                if let Err(error) = ttf
                    .face
                    .load_glyph(glyph_index, freetype::face::LoadFlag::RENDER)
                {
                    tracing::warn!("failed to render TTF glyph U+{:06X}: {error:?}", ch as u32);
                    return None;
                }
                let rendered = ttf.face.glyph().bitmap();
                if rendered.pixel_mode() != Ok(freetype::bitmap::PixelMode::Gray) {
                    tracing::warn!(
                        "rendered TTF glyph U+{:06X} was not 8-bit grayscale",
                        ch as u32
                    );
                    return None;
                }
                if rendered.width() != width as i32 || rendered.rows() != height as i32 {
                    tracing::warn!(
                        "rendered TTF glyph U+{:06X} changed size from {width}x{height} to {}x{}",
                        ch as u32,
                        rendered.width(),
                        rendered.rows()
                    );
                    return None;
                }
                let required = width as usize * height as usize;
                let buffer = rendered.buffer();
                if buffer.len() < required {
                    tracing::warn!(
                        "rendered TTF glyph U+{:06X} has a truncated bitmap buffer",
                        ch as u32
                    );
                    return None;
                }
                let (atlas_layer, atlas_x, atlas_y) = self.stitch(false, width, height, |dst| {
                    dst.copy_from_slice(&buffer[..required]);
                })?;
                Some(GlyphInfo {
                    atlas_layer,
                    colored: false,
                    atlas_x,
                    atlas_y,
                    pixel_w: width,
                    pixel_h: height,
                    draw_w: width as f32 / ttf.oversample,
                    draw_h: height as f32 / ttf.oversample,
                    left,
                    top,
                    advance,
                    bold_offset: 1.0,
                    shadow_offset: 1.0,
                })
            }
            _ => None,
        }
    }
}

pub struct GlyphMap {
    /// Font sets keyed by normalized id (`namespace:path`). Unknown ids render
    /// only MISSING, like vanilla `FontManager.getFontSetRaw`.
    font_sets: HashMap<String, FontSetData>,
    providers: Vec<LoadedProvider>,
    store: RefCell<GlyphStore>,
    /// Vanilla bakes `SpecialGlyphs.MISSING` into every font set.
    missing_glyph: GlyphInfo,
    /// Font pixels per line (the default font's 8px cell).
    pub(crate) cell_h: u32,
}

impl GlyphMap {
    /// Loads every font in the resource stack (vanilla `FontManager.prepare`).
    /// Glyphs are stitched into the atlas on first use.
    pub fn load(sources: FontSources<'_>, device_layer_limit: u32) -> Result<Self, String> {
        let options = sources.options;
        let mut store = GlyphStore::new(device_layer_limit);
        let missing_glyph =
            append_missing_glyph(&mut store).ok_or("font atlas has no room for MISSING")?;
        store.atlases.gray.packer.new_row();
        let ctx = LoadContext { sources };

        let font_ids = discover_font_ids(&sources)?;
        let mut providers = Vec::new();
        let unresolved: HashMap<String, Vec<UnresolvedProvider>> = font_ids
            .iter()
            .map(|id| (id.clone(), load_unresolved_font(id, &ctx, &mut providers)))
            .collect();

        let mut resolved_cache = HashMap::new();
        let mut font_sets = HashMap::new();
        let mut referenced = vec![false; providers.len()];
        for id in font_ids {
            let mut resolved = match resolve_font_providers(&id, &unresolved, &mut resolved_cache) {
                Ok(resolved) => resolved,
                Err(error) => {
                    tracing::warn!("Rejecting font `{id}`: {error}");
                    continue;
                }
            };
            resolved.reverse();
            resolved.retain(|provider| provider.filter.active(options));
            if !resolved.is_empty() {
                for provider in &resolved {
                    referenced[provider.provider_id] = true;
                }
                font_sets.insert(id, build_font_set(&providers, &resolved));
            }
        }
        if !font_sets.contains_key(DEFAULT_FONT) {
            return Err("Default font failed to load".into());
        }
        // No font set reaches these, so their sheets need not stay loaded.
        for (provider, referenced) in providers.iter_mut().zip(referenced) {
            if !referenced {
                *provider = LoadedProvider {
                    glyphs: HashMap::new(),
                    backing: ProviderBacking::None,
                };
            }
        }

        tracing::debug!(font_sets = font_sets.len(), "loaded Minecraft fonts");
        Ok(Self {
            font_sets,
            providers,
            store: RefCell::new(store),
            missing_glyph,
            cell_h: 8,
        })
    }

    /// `SpecialGlyphs.MISSING`, which vanilla's missing font set renders.
    pub(crate) fn missing(&self) -> GlyphInfo {
        self.missing_glyph
    }

    /// `font`'s set, looked up once per run of text; unknown fonts render
    /// MISSING rather than falling back to the default, like vanilla
    /// `FontManager.getFontSetRaw`.
    pub(crate) fn font_set(&self, font: Option<&str>) -> Option<&FontSetData> {
        self.font_sets.get(font.unwrap_or(DEFAULT_FONT))
    }

    /// The glyph for `ch` in `set` (from [`Self::font_set`]). Measuring bakes
    /// it as drawing does, like vanilla `FontSet.DelayedBake`, so a glyph
    /// that can't be stitched is MISSING, advance included, everywhere.
    pub(crate) fn glyph_in(&self, set: Option<&FontSetData>, ch: char) -> GlyphInfo {
        let Some(set) = set else {
            return self.missing_glyph;
        };
        if let Some(&glyph) = set.cache.borrow().get(&ch) {
            return glyph;
        }
        let glyph = set.glyphs.get(&ch).map_or(self.missing_glyph, |&provider| {
            self.provider_glyph(provider, ch)
        });
        set.cache.borrow_mut().insert(ch, glyph);
        glyph
    }

    /// The glyph for `ch` in `font`.
    #[cfg(test)]
    pub(crate) fn glyph(&self, ch: char, font: Option<&str>) -> GlyphInfo {
        self.glyph_in(self.font_set(font), ch)
    }

    /// Vanilla `FontSet.getRandomGlyph`: `pick` chooses an index among the
    /// codepoints of this width, whose non-fishy glyph is returned.
    pub(crate) fn random_glyph(
        &self,
        width: i32,
        set: Option<&FontSetData>,
        pick: impl FnOnce(usize) -> usize,
    ) -> GlyphInfo {
        let Some((set, bucket)) =
            set.and_then(|set| Some((set, set.obfuscation_glyphs.get(&width)?)))
        else {
            return self.missing_glyph;
        };
        let ch = bucket[pick(bucket.len())];
        match set.non_fishy.get(&ch) {
            Some(&provider) => provider.map_or(self.missing_glyph, |provider| {
                self.provider_glyph(provider, ch)
            }),
            None => self.glyph_in(Some(set), ch),
        }
    }

    /// `provider`'s glyph for `ch`, stitched on first use. A glyph that won't
    /// fit renders as MISSING, like vanilla `FontSet.wrappedStitcher`.
    fn provider_glyph(&self, provider: usize, ch: char) -> GlyphInfo {
        let LoadedProvider { glyphs, backing } = &self.providers[provider];
        let ProviderGlyph { metrics, source } = glyphs[&ch];
        let lazy = match source {
            ProviderGlyphSource::Ready(glyph) => return glyph,
            ProviderGlyphSource::Lazy(lazy) => lazy,
        };
        let mut store = self.store.borrow_mut();
        if let Some(&glyph) = store.baked.get(&(provider, ch)) {
            return glyph;
        }
        let glyph = store
            .bake(backing, ch, lazy, metrics.advance)
            .unwrap_or(self.missing_glyph);
        store.baked.insert((provider, ch), glyph);
        glyph
    }

    /// GPU layers for the pages stitching has opened: a power of two, so the
    /// texture arrays rarely grow, within the atlas's page cap.
    pub(crate) fn wanted_layers(&self, colored: bool) -> u32 {
        let store = self.store.borrow();
        let atlas = store.atlases.get(colored);
        atlas
            .packer
            .layers()
            .next_power_of_two()
            .min(atlas.max_layers)
    }

    /// The pixels of glyphs stitched since [`Self::clear_uploads`], and where
    /// each goes.
    pub(crate) fn pending_uploads(&mut self) -> (&[u8], &[GlyphUpload]) {
        let store = self.store.get_mut();
        (&store.upload_bytes, &store.uploads)
    }

    /// Drops the queued glyphs on the first `layers` pages of each atlas,
    /// grayscale then colour, which were uploaded, keeping the rest for when
    /// the atlas has grown to hold them.
    pub(crate) fn clear_uploads(&mut self, layers: [u32; 2]) {
        let store = self.store.get_mut();
        let pending = std::mem::take(&mut store.upload_bytes);
        store.uploads.retain_mut(|upload| {
            if upload.fits(layers) {
                return false;
            }
            let offset = aligned_end(&store.upload_bytes);
            store.upload_bytes.resize(offset, 0);
            store
                .upload_bytes
                .extend_from_slice(&pending[upload.offset..][..upload.len()]);
            upload.offset = offset;
            true
        });
    }
}

/// Where the next glyph's pixels start: `vkCmdCopyBufferToImage` wants
/// every region 4-byte aligned.
fn aligned_end(bytes: &[u8]) -> usize {
    bytes.len().next_multiple_of(4)
}

struct LoadContext<'a> {
    sources: FontSources<'a>,
}

/// The resource `id` under `prefix` (`Identifier.withPrefix`).
fn resource_id(id: &str, prefix: &str) -> Result<ResourceId, String> {
    let AssetId { namespace, path } = AssetId::parse(id);
    let path = format!("{prefix}{path}");
    ResourceId::from_parts(namespace, &path).map_err(|error| error.to_string())
}

fn normalize_resource_id(id: &str) -> Result<String, String> {
    Ok(resource_id(id, "")?.to_string())
}

fn font_resource_id(id: &str) -> Result<ResourceId, String> {
    let id = resource_id(id, "font/")?;
    ResourceId::from_parts(id.namespace(), &format!("{}.json", id.path()))
        .map_err(|error| error.to_string())
}

/// Every visible font id, preserving namespaces and sorted lookup order.
fn discover_font_ids(sources: &FontSources<'_>) -> Result<Vec<String>, String> {
    let resources = sources
        .resources
        .list_resources("font", &|id| id.path().ends_with(".json"))
        .map_err(|error| format!("failed to discover fonts: {error}"))?;
    let mut ids: Vec<_> = resources
        .keys()
        .filter_map(|id| {
            let path = id.path().strip_prefix("font/")?.strip_suffix(".json")?;
            Some(format!("{}:{path}", id.namespace()))
        })
        .collect();
    ids.sort();
    Ok(ids)
}

/// A provider definition as decoded by vanilla's `GlyphProviderDefinition`
/// codecs; decoding failures reject the whole font file.
enum ProviderDefinition {
    Space(Vec<(char, f32)>),
    Bitmap(BitmapDefinition),
    Unihex {
        hex_file: String,
        overrides: Vec<UnihexOverride>,
    },
    Ttf(TtfDefinition),
    Reference(String),
}

struct BitmapDefinition {
    file: String,
    height: i32,
    ascent: i32,
    chars: Vec<Vec<char>>,
}

#[derive(Clone, Copy)]
struct UnihexOverride {
    from: u32,
    to: u32,
    left: u8,
    right: u8,
}

#[cfg_attr(not(feature = "ttf-fonts"), allow(dead_code))]
struct TtfDefinition {
    file: String,
    size: f32,
    oversample: f32,
    shift: (f32, f32),
    skip: HashSet<char>,
}

fn required_str<'a>(map: &'a Map<String, Value>, key: &str, kind: &str) -> Result<&'a str, String> {
    map.get(key)
        .and_then(Value::as_str)
        .ok_or_else(|| format!("{kind} provider has no `{key}` string"))
}

fn optional_number(map: &Map<String, Value>, key: &str, kind: &str) -> Result<Option<f64>, String> {
    map.get(key)
        .map(|value| {
            value
                .as_f64()
                .ok_or_else(|| format!("{kind} provider `{key}` is not a number"))
        })
        .transpose()
}

fn single_codepoint(text: &str) -> Option<char> {
    let mut chars = text.chars();
    let ch = chars.next()?;
    chars.next().is_none().then_some(ch)
}

/// Reads one font JSON (vanilla `FontManager.loadResourceStack` decodes a
/// whole file or skips it).
fn read_font_definition(
    path: &ResourceContent,
) -> Result<Vec<(ProviderDefinition, FontFilter)>, String> {
    let text = read_text_file_bounded(path, MAX_FONT_DEFINITION_BYTES, "font definition")?;
    let value: Value = serde_json::from_str(&text).map_err(|error| error.to_string())?;
    value
        .get("providers")
        .and_then(Value::as_array)
        .ok_or_else(|| "font definition has no `providers` list".to_owned())?
        .iter()
        .map(|entry| {
            let map = entry
                .as_object()
                .ok_or_else(|| "font provider is not an object".to_owned())?;
            Ok((
                parse_provider(map)?,
                FontFilter::from_json(map.get("filter")),
            ))
        })
        .collect()
}

fn parse_provider(map: &Map<String, Value>) -> Result<ProviderDefinition, String> {
    let kind = map
        .get("type")
        .and_then(Value::as_str)
        .ok_or_else(|| "font provider has no `type`".to_owned())?;
    Ok(match kind {
        "reference" => {
            ProviderDefinition::Reference(normalize_resource_id(required_str(map, "id", kind)?)?)
        }
        "space" => {
            let advances = map
                .get("advances")
                .and_then(Value::as_object)
                .ok_or_else(|| "space provider has no `advances` map".to_owned())?;
            let advances = advances
                .iter()
                .map(|(key, value)| {
                    let ch = single_codepoint(key).ok_or_else(|| {
                        format!("space provider key `{key}` is not one codepoint")
                    })?;
                    let advance = value.as_f64().ok_or_else(|| {
                        format!("space provider advance for `{key}` is not a number")
                    })?;
                    Ok((ch, advance as f32))
                })
                .collect::<Result<_, String>>()?;
            ProviderDefinition::Space(advances)
        }
        "bitmap" => ProviderDefinition::Bitmap(parse_bitmap_definition(map)?),
        "unihex" => ProviderDefinition::Unihex {
            hex_file: required_str(map, "hex_file", kind)?.to_owned(),
            overrides: parse_unihex_overrides(map.get("size_overrides"))?,
        },
        "ttf" => ProviderDefinition::Ttf(parse_ttf_definition(map)?),
        other => return Err(format!("unknown font provider type `{other}`")),
    })
}

/// Vanilla `BitmapProvider.Definition` codec, including its validators.
fn parse_bitmap_definition(map: &Map<String, Value>) -> Result<BitmapDefinition, String> {
    let file = required_str(map, "file", "bitmap")?.to_owned();
    let height = optional_number(map, "height", "bitmap")?.map_or(8, |height| height as i32);
    let ascent = optional_number(map, "ascent", "bitmap")?
        .ok_or_else(|| "bitmap provider has no `ascent`".to_owned())? as i32;
    if ascent > height {
        return Err(format!("ascent {ascent} higher than height {height}"));
    }
    let chars = map
        .get("chars")
        .and_then(Value::as_array)
        .ok_or_else(|| "bitmap provider has no `chars` list".to_owned())?
        .iter()
        .map(|row| {
            row.as_str()
                .map(|row| row.chars().collect::<Vec<_>>())
                .ok_or_else(|| "bitmap provider `chars` has a non-string row".to_owned())
        })
        .collect::<Result<Vec<_>, _>>()?;
    let width = chars.first().map_or(0, Vec::len);
    if width == 0 {
        return Err("expected to find data in codepoint grid".into());
    }
    if chars.iter().any(|row| row.len() != width) {
        return Err("lines in codepoint grid have to be the same length".into());
    }
    if chars.len() * width > MAX_PROVIDER_GLYPHS {
        return Err(format!(
            "bitmap provider declares more than {MAX_PROVIDER_GLYPHS} cells"
        ));
    }
    Ok(BitmapDefinition {
        file,
        height,
        ascent,
        chars,
    })
}

/// Vanilla `UnihexProvider.OverrideRange` codec.
fn parse_unihex_overrides(value: Option<&Value>) -> Result<Vec<UnihexOverride>, String> {
    let Some(ranges) = value else {
        return Ok(Vec::new());
    };
    let ranges = ranges
        .as_array()
        .ok_or_else(|| "unihex `size_overrides` is not a list".to_owned())?;
    ranges
        .iter()
        .map(|range| {
            let invalid = || format!("invalid unihex size override {range}");
            let map = range.as_object().ok_or_else(invalid)?;
            let codepoint = |key| map.get(key).and_then(json_codepoint).ok_or_else(invalid);
            let bound = |key| {
                map.get(key)
                    .and_then(Value::as_u64)
                    .and_then(|value| u8::try_from(value).ok())
                    .ok_or_else(invalid)
            };
            let (from, to) = (codepoint("from")?, codepoint("to")?);
            let (left, right) = (bound("left")?, bound("right")?);
            if from >= to || left > right || right >= 32 {
                return Err(invalid());
            }
            Ok(UnihexOverride {
                from,
                to,
                left,
                right,
            })
        })
        .collect()
}

/// Vanilla `TrueTypeGlyphProviderDefinition` codec.
fn parse_ttf_definition(map: &Map<String, Value>) -> Result<TtfDefinition, String> {
    let file = required_str(map, "file", "ttf")?.to_owned();
    let size = optional_number(map, "size", "ttf")?.unwrap_or(11.0) as f32;
    let oversample = optional_number(map, "oversample", "ttf")?.unwrap_or(1.0) as f32;
    let shift = match map.get("shift") {
        None => (0.0, 0.0),
        Some(value) => {
            let shift: Option<Vec<f32>> = value.as_array().and_then(|values| {
                values
                    .iter()
                    .map(|value| value.as_f64().map(|value| value as f32))
                    .collect()
            });
            match shift.as_deref() {
                Some(&[x, y]) if (-512.0..=512.0).contains(&x) && (-512.0..=512.0).contains(&y) => {
                    (x, y)
                }
                _ => return Err("ttf `shift` must be two numbers in [-512, 512]".into()),
            }
        }
    };
    let skip = match map.get("skip") {
        None => HashSet::new(),
        Some(Value::String(value)) => value.chars().collect(),
        Some(Value::Array(values)) => values
            .iter()
            .map(|value| {
                value
                    .as_str()
                    .ok_or("ttf `skip` list has a non-string value")
            })
            .collect::<Result<Vec<_>, _>>()?
            .concat()
            .chars()
            .collect(),
        Some(_) => return Err("ttf `skip` must be a string or list of strings".into()),
    };
    Ok(TtfDefinition {
        file,
        size,
        oversample,
        shift,
        skip,
    })
}

fn load_unresolved_font(
    font_id: &str,
    ctx: &LoadContext<'_>,
    loaded_providers: &mut Vec<LoadedProvider>,
) -> Vec<UnresolvedProvider> {
    let id = match font_resource_id(font_id) {
        Ok(id) => id,
        Err(error) => return vec![UnresolvedProvider::Invalid(error)],
    };
    let stack = ctx
        .sources
        .resources
        .get_resource_stack(&id)
        .map_err(|error| error.to_string());
    let stack = match stack {
        Ok(stack) => stack,
        Err(error) => return vec![UnresolvedProvider::Invalid(error)],
    };
    let mut providers = Vec::new();
    for resource in stack {
        let content = resource.content();
        let definitions = match read_font_definition(content) {
            Ok(definitions) => definitions,
            Err(error) => {
                tracing::warn!(
                    "Unable to load font `{font_id}` in {:?}: {error}",
                    content.origin()
                );
                continue;
            }
        };
        // Vanilla stores every resource's providers reversed, resolves the
        // dependency graph, then reverses the final list into lookup priority.
        for (definition, filter) in definitions.into_iter().rev() {
            if let ProviderDefinition::Reference(id) = definition {
                providers.push(UnresolvedProvider::Reference { id, filter });
                continue;
            }
            match load_provider(&definition, ctx) {
                Ok(Some(provider)) => {
                    let provider_id = loaded_providers.len();
                    loaded_providers.push(provider);
                    providers.push(UnresolvedProvider::Loaded {
                        provider_id,
                        filter,
                    });
                }
                Ok(None) => {}
                // Vanilla `safeLoad`: a provider that fails to load rejects
                // its whole font.
                Err(error) => providers.push(UnresolvedProvider::Invalid(format!(
                    "{} in {:?}: {error}",
                    content.id(),
                    content.origin()
                ))),
            }
        }
    }
    providers
}

fn load_provider(
    definition: &ProviderDefinition,
    ctx: &LoadContext<'_>,
) -> Result<Option<LoadedProvider>, String> {
    Ok(Some(match definition {
        ProviderDefinition::Space(advances) => LoadedProvider {
            glyphs: advances
                .iter()
                .map(|&(ch, advance)| (ch, ProviderGlyph::ready(space_glyph(advance))))
                .collect(),
            backing: ProviderBacking::None,
        },
        ProviderDefinition::Bitmap(definition) => load_bitmap_provider(definition, ctx)?,
        ProviderDefinition::Unihex {
            hex_file,
            overrides,
        } => load_unihex_provider(hex_file, overrides, ctx)?,
        #[cfg(feature = "ttf-fonts")]
        ProviderDefinition::Ttf(definition) => return load_ttf_provider(definition, ctx),
        #[cfg(not(feature = "ttf-fonts"))]
        ProviderDefinition::Ttf(definition) => {
            // TODO: a pure-Rust rasterizer so ttf fonts load without FreeType.
            tracing::warn!(
                "Skipping ttf font {}: built without the ttf-fonts feature",
                definition.file
            );
            return Ok(None);
        }
        ProviderDefinition::Reference(_) => unreachable!("references are resolved, not loaded"),
    }))
}

/// Vanilla `FontManager.resolveProviders`, minus repeated (provider, filter)
/// pairs: lookup takes the first match, so a repeat never changes a glyph, and
/// without them nested references can't grow a font exponentially. Like
/// `DependencySorter`, a font's references resolve before it, but from a
/// stack of its own, so no chain is too deep.
fn resolve_font_providers(
    id: &str,
    unresolved: &HashMap<String, Vec<UnresolvedProvider>>,
    cache: &mut HashMap<String, Vec<ResolvedProvider>>,
) -> Result<Vec<ResolvedProvider>, String> {
    // Each font with how many of its entries have been checked for an
    // unresolved reference, so none is checked twice.
    let mut stack = vec![(id, 0)];
    let mut visiting = HashSet::new();
    while let Some((current, checked)) = stack.pop() {
        if cache.contains_key(current) {
            continue;
        }
        let Some(entries) = unresolved.get(current) else {
            return Err(format!("font reference `{current}` does not exist"));
        };
        let pending =
            entries[checked..]
                .iter()
                .enumerate()
                .find_map(|(offset, entry)| match entry {
                    UnresolvedProvider::Reference { id, .. } if !cache.contains_key(id) => {
                        Some((checked + offset + 1, id))
                    }
                    _ => None,
                });
        if let Some((checked, next)) = pending {
            visiting.insert(current);
            if visiting.contains(next.as_str()) {
                return Err(format!("font reference cycle includes `{next}`"));
            }
            stack.push((current, checked));
            stack.push((next, 0));
            continue;
        }
        // Lookup runs the list backwards, so walking it that way keeps the copy
        // lookup reaches first, and a repeated reference adds nothing.
        let mut resolved = Vec::new();
        let mut seen = HashSet::new();
        let mut seen_references = HashSet::new();
        let mut add = |provider_id: usize, filter: FontFilter| {
            if seen.insert((provider_id, filter)) {
                resolved.push(ResolvedProvider {
                    provider_id,
                    filter,
                });
            }
        };
        for entry in entries.iter().rev() {
            match entry {
                UnresolvedProvider::Loaded {
                    provider_id,
                    filter,
                } => add(*provider_id, *filter),
                UnresolvedProvider::Reference {
                    id: referenced,
                    filter,
                } => {
                    if seen_references.insert((referenced, *filter)) {
                        for provider in cache[referenced].iter().rev() {
                            add(provider.provider_id, filter.merge(provider.filter));
                        }
                    }
                }
                UnresolvedProvider::Invalid(error) => return Err(error.clone()),
            }
        }
        resolved.reverse();
        visiting.remove(current);
        cache.insert(current.to_owned(), resolved);
    }
    Ok(cache[id].clone())
}

fn build_font_set(loaded: &[LoadedProvider], providers: &[ResolvedProvider]) -> FontSetData {
    let mut glyphs: HashMap<char, usize> = HashMap::new();
    let mut non_fishy: HashMap<char, Option<usize>> = HashMap::new();
    for resolved in providers {
        let provider = resolved.provider_id;
        for (&ch, glyph) in &loaded[provider].glyphs {
            match glyphs.entry(ch) {
                Entry::Vacant(entry) => {
                    if glyph.metrics.fishy() {
                        non_fishy.insert(ch, None);
                    }
                    entry.insert(provider);
                }
                Entry::Occupied(_) => {
                    if let Some(slot @ None) = non_fishy.get_mut(&ch)
                        && !glyph.metrics.fishy()
                    {
                        *slot = Some(provider);
                    }
                }
            }
        }
    }

    // The bucket order is unobservable: vanilla picks from it with a randomly
    // seeded `RandomSource`.
    let mut supported: Vec<char> = glyphs.keys().copied().collect();
    supported.sort_unstable();
    let mut obfuscation_glyphs: HashMap<i32, Vec<char>> = HashMap::new();
    for ch in supported {
        let advance = loaded[glyphs[&ch]].glyphs[&ch].metrics.advance;
        obfuscation_glyphs
            .entry(advance.ceil() as i32)
            .or_default()
            .push(ch);
    }

    FontSetData {
        glyphs,
        non_fishy,
        obfuscation_glyphs,
        cache: RefCell::default(),
    }
}

fn load_bitmap_provider(
    definition: &BitmapDefinition,
    ctx: &LoadContext<'_>,
) -> Result<LoadedProvider, String> {
    let rows = definition.chars.len() as u32;
    let cols = definition.chars[0].len() as u32;
    let path = ctx
        .sources
        .resolve(&resource_id(&definition.file, "textures/")?)?;
    let image = load_bitmap_image_bounded(&path)?.to_rgba8();
    // Vanilla `BitmapProvider.Definition.load` floors the cell size.
    let pixel_w = image.width() / cols;
    let pixel_h = image.height() / rows;
    if pixel_w == 0 || pixel_h == 0 {
        return Err(format!(
            "bitmap {} is smaller than its {cols}x{rows} grid",
            path.id()
        ));
    }
    let pixel_scale = definition.height as f32 / pixel_h as f32;
    let mut glyphs = HashMap::new();

    for (row, row_chars) in definition.chars.iter().enumerate() {
        for (col, &ch) in row_chars.iter().enumerate() {
            if ch == '\0' {
                continue;
            }
            let source = (col as u32 * pixel_w, row as u32 * pixel_h, pixel_w, pixel_h);
            let actual_w = actual_glyph_width(&image, source);
            // Vanilla: (int)(0.5 + actualWidth * pixelScale) + 1.
            let advance = ((0.5 + actual_w as f32 * pixel_scale) as u32 + 1) as f32;
            // A cell larger than a page fails to stitch when baked.
            let glyph = ProviderGlyph {
                metrics: GlyphMetrics {
                    advance,
                    bold_offset: 1.0,
                },
                source: ProviderGlyphSource::Lazy(LazyGlyph::Bitmap {
                    col: col as u32,
                    row: row as u32,
                }),
            };
            if glyphs.insert(ch, glyph).is_some() {
                tracing::warn!(
                    "Codepoint U+{:04X} declared multiple times in {}",
                    ch as u32,
                    path.id()
                );
            }
        }
    }
    let backing = if glyphs.is_empty() {
        ProviderBacking::None
    } else {
        ProviderBacking::Bitmap(BitmapSheet {
            image,
            pixel_w,
            pixel_h,
            draw_w: pixel_w as f32 * pixel_scale,
            draw_h: definition.height as f32,
            top: 7.0 - definition.ascent as f32,
        })
    };
    Ok(LoadedProvider { glyphs, backing })
}

fn blit_bitmap_cell_rgba(dst: &mut [u8], image: &image::RgbaImage, source: (u32, u32, u32, u32)) {
    let (src_x, src_y, width, height) = source;
    for row in 0..height {
        for col in 0..width {
            let pixel = image.get_pixel(src_x + col, src_y + row).0;
            let offset = (row * width + col) as usize * 4;
            dst[offset..offset + 4].copy_from_slice(&pixel);
        }
    }
}

fn load_unihex_provider(
    hex_file: &str,
    overrides: &[UnihexOverride],
    ctx: &LoadContext<'_>,
) -> Result<LoadedProvider, String> {
    let path = ctx.sources.resolve(&resource_id(hex_file, "")?)?;
    let unihex = load_unihex_zip(&path, overrides)?;
    let mut glyphs = HashMap::with_capacity(unihex.len());
    for (index, glyph) in unihex.iter().enumerate() {
        glyphs.insert(
            glyph.ch,
            ProviderGlyph {
                metrics: glyph.metrics(),
                source: ProviderGlyphSource::Lazy(LazyGlyph::Unihex(index)),
            },
        );
    }
    Ok(LoadedProvider {
        glyphs,
        backing: ProviderBacking::Unihex(unihex),
    })
}

/// Reads the version of the FreeType library actually linked at runtime.
#[cfg(feature = "ttf-fonts")]
fn freetype_version(library: &freetype::Library) -> (i32, i32, i32) {
    let (mut major, mut minor, mut patch) = (0, 0, 0);
    // SAFETY: library owns a live FT_Library and each output is writable.
    unsafe { FT_Library_Version(library.raw(), &mut major, &mut minor, &mut patch) };
    (major, minor, patch)
}

/// Loads TrueType metrics using a patched FreeType, deferring glyph
/// rasterization until render time. Older runtimes skip the provider so the
/// rest of the font stack can still load.
#[cfg(feature = "ttf-fonts")]
fn load_ttf_provider(
    definition: &TtfDefinition,
    ctx: &LoadContext<'_>,
) -> Result<Option<LoadedProvider>, String> {
    let library = freetype::Library::init()
        .map_err(|error| format!("failed to initialize FreeType: {error:?}"))?;
    let (major, minor, patch) = freetype_version(&library);
    // Check before opening a pack font. The version bundled at build time
    // and the version a dynamic linker loads can differ.
    if (major, minor, patch) < MIN_PACK_FREETYPE_VERSION {
        tracing::warn!(
            "Skipping ttf font {}: FreeType {major}.{minor}.{patch} predates the Minecraft2Shell fix",
            definition.file
        );
        return Ok(None);
    }
    let TtfDefinition {
        size,
        oversample,
        shift,
        ref skip,
        ..
    } = *definition;
    if !size.is_finite() || size <= 0.0 {
        return Err(format!("invalid ttf size {size}"));
    }
    if !(oversample.is_finite() && oversample > 0.0) {
        return Err(format!("invalid ttf oversample {oversample}"));
    }

    let path = ctx
        .sources
        .resolve(&resource_id(&definition.file, "font/")?)?;
    let bytes = read_file_bounded(&path, MAX_TTF_BYTES, "TTF font")?;
    let mut face = library
        .new_memory_face(bytes, 0)
        .map_err(|error| format!("failed to parse ttf font {}: {error:?}", path.id()))?;
    let face_ptr = face.raw_mut() as freetype::ffi::FT_Face;

    let format_ptr = unsafe { FT_Get_Font_Format(face_ptr) };
    if format_ptr.is_null() {
        return Err(format!("could not determine font format for {}", path.id()));
    }
    let format = unsafe { CStr::from_ptr(format_ptr) }
        .to_string_lossy()
        .into_owned();
    if format != "TrueType" {
        return Err(format!(
            "font {} is not in TTF format, was {format}",
            path.id()
        ));
    }

    let charmap_error =
        unsafe { freetype::ffi::FT_Select_Charmap(face_ptr, freetype::ffi::FT_ENCODING_UNICODE) };
    if charmap_error != freetype::ffi::FT_Err_Ok {
        return Err(format!(
            "failed to select Unicode charmap for {}: FreeType error {charmap_error}",
            path.id()
        ));
    }

    let pixels_per_em_f = (size * oversample).round();
    if !pixels_per_em_f.is_finite() || pixels_per_em_f <= 0.0 || pixels_per_em_f > u32::MAX as f32 {
        return Err(format!("invalid ttf pixel size {pixels_per_em_f}"));
    }
    let pixels_per_em = pixels_per_em_f as u32;
    face.set_pixel_sizes(pixels_per_em, pixels_per_em)
        .map_err(|error| format!("failed to set TTF pixel size: {error:?}"))?;

    let mut delta = freetype::Vector {
        x: (shift.0 * oversample * 64.0).round() as freetype::ffi::FT_Pos,
        y: (-shift.1 * oversample * 64.0).round() as freetype::ffi::FT_Pos,
    };
    unsafe {
        freetype::ffi::FT_Set_Transform(face_ptr, ptr::null_mut(), &mut delta);
    }

    let mut supported_entries = Vec::new();
    for (codepoint, index) in face.chars() {
        let Some(ch) = u32::try_from(codepoint).ok().and_then(char::from_u32) else {
            continue;
        };
        if skip.contains(&ch) {
            continue;
        }
        if supported_entries.len() >= MAX_PROVIDER_GLYPHS {
            return Err(format!(
                "TTF provider {} exposes more than {MAX_PROVIDER_GLYPHS} Unicode glyphs",
                path.id()
            ));
        }
        supported_entries.push((ch, index.get()));
    }
    let mut glyphs = HashMap::with_capacity(supported_entries.len());

    // Vanilla loads metrics with the raw flags 0x400008
    // (FT_LOAD_BITMAP_METRICS_ONLY | FT_LOAD_NO_BITMAP); freetype-rs 0.38 has
    // no named constant for the former.
    const VANILLA_METRICS_LOAD_FLAGS: freetype::ffi::FT_Int32 = 0x400008;

    for (ch, index) in supported_entries {
        let load_error =
            unsafe { freetype::ffi::FT_Load_Glyph(face_ptr, index, VANILLA_METRICS_LOAD_FLAGS) };
        if load_error != freetype::ffi::FT_Err_Ok {
            return Err(format!(
                "failed to load TTF metrics for U+{:06X}: FreeType error {load_error}",
                ch as u32
            ));
        }
        let slot = face.glyph();
        let advance = slot.advance().x as f32 / 64.0 / oversample;
        let bitmap = slot.bitmap();
        let width = u32::try_from(bitmap.width())
            .map_err(|_| format!("negative TTF bitmap width for U+{:06X}", ch as u32))?;
        let height = u32::try_from(bitmap.rows())
            .map_err(|_| format!("negative TTF bitmap height for U+{:06X}", ch as u32))?;
        let bearing_left = slot.bitmap_left() as f32 / oversample;
        let bearing_top = slot.bitmap_top() as f32 / oversample;
        if width == 0 || height == 0 {
            glyphs.insert(ch, ProviderGlyph::ready(space_glyph(advance)));
            continue;
        }
        glyphs.insert(
            ch,
            ProviderGlyph {
                metrics: GlyphMetrics {
                    advance,
                    bold_offset: 1.0,
                },
                source: ProviderGlyphSource::Lazy(LazyGlyph::Ttf {
                    glyph_index: index,
                    width,
                    height,
                    left: bearing_left,
                    top: 7.0 - bearing_top,
                }),
            },
        );
    }

    Ok(Some(LoadedProvider {
        glyphs,
        backing: ProviderBacking::Ttf(TtfFont { face, oversample }),
    }))
}

fn json_codepoint(value: &serde_json::Value) -> Option<u32> {
    if let Some(number) = value.as_u64() {
        return number.try_into().ok();
    }
    let text = value.as_str()?;
    let mut chars = text.chars();
    let codepoint = chars.next()? as u32;
    chars.next().is_none().then_some(codepoint)
}

fn load_unihex_zip(
    content: &ResourceContent,
    overrides: &[UnihexOverride],
) -> Result<Vec<UnihexGlyph>, String> {
    let bytes = read_file_bounded(content, MAX_UNIHEX_ZIP_BYTES as usize, "Unihex archive")?;
    let zip_bytes = bytes.len() as u64;
    let mut archive =
        zip::ZipArchive::new(Cursor::new(bytes)).map_err(|error| error.to_string())?;
    validate_unihex_archive_header(zip_bytes, archive.len())?;

    let mut raw: HashMap<u32, ([u32; 16], u8)> = HashMap::new();
    let mut actual_uncompressed = 0u64;
    let mut parsed_records = 0usize;

    for index in 0..archive.len() {
        let entry = archive.by_index(index).map_err(|error| error.to_string())?;
        let entry_name = entry
            .name()
            .map_err(|error| error.to_string())?
            .into_owned();
        if !entry_name.ends_with(".hex") {
            continue;
        }
        let mut reader = BufReader::new(entry);
        let mut line = Vec::with_capacity(128);
        let mut line_number = 0usize;
        let mut actual_entry_bytes = 0u64;
        loop {
            let next_line_number = line_number + 1;
            let read = read_unihex_line_bounded(
                &mut reader,
                &mut line,
                &entry_name,
                next_line_number,
                &mut actual_entry_bytes,
                &mut actual_uncompressed,
            )?;
            if read == 0 {
                break;
            }
            line_number = next_line_number;
            let line = std::str::from_utf8(&line).map_err(|error| {
                format!("invalid UTF-8 in Unihex member {entry_name} line {line_number}: {error}")
            })?;
            if parse_unihex_line(line, line_number, &mut raw)? {
                parsed_records += 1;
                if parsed_records > MAX_PROVIDER_GLYPHS {
                    return Err(format!(
                        "Unihex provider contains more than {MAX_PROVIDER_GLYPHS} glyph records"
                    ));
                }
            }
        }
    }

    let mut glyphs: Vec<_> = raw
        .into_iter()
        .filter_map(|(codepoint, (rows, bit_width))| {
            let ch = char::from_u32(codepoint)?;
            let (left, right) = overrides
                .iter()
                .find(|range| (range.from..=range.to).contains(&codepoint))
                .map(|range| (range.left, range.right))
                .unwrap_or_else(|| calculate_unihex_bounds(&rows, bit_width));
            Some(UnihexGlyph {
                ch,
                rows,
                left,
                right,
            })
        })
        .collect();
    glyphs.sort_unstable_by_key(|glyph| glyph.ch as u32);
    Ok(glyphs)
}

fn parse_unihex_line(
    line: &str,
    line_number: usize,
    out: &mut HashMap<u32, ([u32; 16], u8)>,
) -> Result<bool, String> {
    let line = line.trim_end_matches(['\r', '\n']);
    if line.is_empty() {
        return Ok(false);
    }
    let Some((codepoint_text, bitmap)) = line.split_once(':') else {
        return Err(format!("invalid Unihex line {line_number}: missing colon"));
    };
    if !matches!(codepoint_text.len(), 4..=6) {
        return Err(format!("invalid Unihex codepoint at line {line_number}"));
    }
    let codepoint = u32::from_str_radix(codepoint_text, 16)
        .map_err(|_| format!("invalid Unihex codepoint at line {line_number}"))?;
    let bit_width: u8 = match bitmap.len() {
        32 => 8,
        64 => 16,
        96 => 24,
        128 => 32,
        _ => {
            return Err(format!("invalid Unihex bitmap width at line {line_number}"));
        }
    };
    let digits_per_row = bitmap.len() / 16;
    let mut rows = [0u32; 16];
    for (row, slot) in rows.iter_mut().enumerate() {
        let start = row * digits_per_row;
        let end = start + digits_per_row;
        let value = u32::from_str_radix(&bitmap[start..end], 16)
            .map_err(|_| format!("invalid Unihex bitmap at line {line_number}"))?;
        *slot = if bit_width == 32 {
            value
        } else {
            value << (32 - bit_width)
        };
    }
    out.insert(codepoint, (rows, bit_width));
    Ok(true)
}

#[cfg(test)]
fn parse_unihex_text(text: &str, out: &mut HashMap<u32, ([u32; 16], u8)>) -> Result<(), String> {
    for (line_number, line) in text.lines().enumerate() {
        parse_unihex_line(line, line_number + 1, out)?;
    }
    Ok(())
}

fn calculate_unihex_bounds(rows: &[u32; 16], bit_width: u8) -> (u8, u8) {
    let mask = rows.iter().fold(0u32, |mask, &row| mask | row);
    if mask == 0 {
        return (0, bit_width);
    }
    (
        mask.leading_zeros() as u8,
        (31 - mask.trailing_zeros()) as u8,
    )
}

fn unihex_glyph_info(placement: (u32, u32, u32), glyph: &UnihexGlyph) -> GlyphInfo {
    let (atlas_layer, atlas_x, atlas_y) = placement;
    let GlyphMetrics {
        advance,
        bold_offset,
    } = glyph.metrics();
    GlyphInfo {
        atlas_layer,
        colored: false,
        atlas_x,
        atlas_y,
        pixel_w: glyph.pixel_width(),
        pixel_h: 16,
        draw_w: glyph.pixel_width() as f32 / 2.0,
        draw_h: 8.0,
        left: 0.0,
        top: 0.0,
        advance,
        bold_offset,
        shadow_offset: 0.5,
    }
}

fn blit_unihex_glyph(dst: &mut [u8], glyph: &UnihexGlyph) {
    let width = glyph.pixel_width();
    for (row_index, &row) in glyph.rows.iter().enumerate() {
        for column in 0..width {
            let bit = u32::from(glyph.left) + column;
            let on = bit < 32 && (row & (1u32 << (31 - bit))) != 0;
            dst[row_index * width as usize + column as usize] = if on { 255 } else { 0 };
        }
    }
}

/// Vanilla `SpecialGlyphs.MISSING`: a 5x8 white border with a transparent
/// interior, advance 6.
fn append_missing_glyph(store: &mut GlyphStore) -> Option<GlyphInfo> {
    let (atlas_layer, atlas_x, atlas_y) = store.stitch(false, 5, 8, |dst| {
        for y in 0..8 {
            for x in 0..5 {
                let edge = x == 0 || x == 4 || y == 0 || y == 7;
                dst[y * 5 + x] = if edge { 255 } else { 0 };
            }
        }
    })?;
    Some(GlyphInfo {
        atlas_layer,
        colored: false,
        atlas_x,
        atlas_y,
        pixel_w: 5,
        pixel_h: 8,
        draw_w: 5.0,
        draw_h: 8.0,
        left: 0.0,
        top: 0.0,
        advance: 6.0,
        bold_offset: 1.0,
        shadow_offset: 1.0,
    })
}

fn space_glyph(advance: f32) -> GlyphInfo {
    GlyphInfo {
        atlas_layer: 0,
        colored: false,
        atlas_x: 0,
        atlas_y: 0,
        pixel_w: 0,
        pixel_h: 0,
        draw_w: 0.0,
        draw_h: 0.0,
        left: 0.0,
        top: 0.0,
        advance,
        bold_offset: 1.0,
        shadow_offset: 1.0,
    }
}

fn actual_glyph_width(image: &image::RgbaImage, cell: (u32, u32, u32, u32)) -> u32 {
    let (x0, y0, cell_w, cell_h) = cell;
    for x in (0..cell_w).rev() {
        if (0..cell_h).any(|y| image.get_pixel(x0 + x, y0 + y)[3] != 0) {
            return x + 1;
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use std::cell::OnceCell;
    use std::path::{Path, PathBuf};

    use super::*;
    use crate::resources::managers::MultiPackResourceManager;
    use crate::test_util::test_resources;

    /// A temp dir with resource fixtures, removed on drop.
    struct Fixture {
        root: PathBuf,
        context_resources: OnceCell<MultiPackResourceManager>,
    }

    impl Fixture {
        fn new() -> Self {
            let root = std::env::temp_dir().join(format!("pomme-font-{}", uuid::Uuid::new_v4()));
            Self {
                root,
                context_resources: OnceCell::new(),
            }
        }

        fn jar(&self) -> PathBuf {
            self.root.join("jar")
        }

        fn path(&self, path: &Path) -> PathBuf {
            if let Ok(relative) = path.strip_prefix("jar_assets") {
                self.jar().join("assets").join(relative)
            } else if path.starts_with("example") {
                self.root.join("assets").join(path)
            } else {
                self.root.join(path)
            }
        }

        fn resources(&self, packs: &[PathBuf]) -> MultiPackResourceManager {
            let roots: Vec<_> = std::iter::once(self.jar())
                .chain(packs.iter().cloned())
                .collect();
            test_resources(&roots)
        }

        fn write(&self, path: impl AsRef<Path>, contents: impl AsRef<[u8]>) {
            let path = self.path(path.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, contents).unwrap();
        }

        fn write_png(&self, path: impl AsRef<Path>, image: &image::RgbaImage) {
            let path = self.path(path.as_ref());
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            image.save(path).unwrap();
        }

        fn load(&self) -> Result<GlyphMap, String> {
            GlyphMap::load(
                FontSources {
                    resources: &self.resources(&[]),
                    options: FontOptions::default(),
                },
                u32::MAX,
            )
        }

        fn context(&self) -> LoadContext<'_> {
            LoadContext {
                sources: FontSources {
                    resources: self
                        .context_resources
                        .get_or_init(|| test_resources(std::slice::from_ref(&self.root))),
                    options: FontOptions::default(),
                },
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.root);
        }
    }

    const DEFAULT_SPACE: &str = r#"{"providers":[{"type":"space","advances":{"A":5.0}}]}"#;

    fn bitmap(file: &str, chars: &[&str], height: i32, ascent: i32) -> BitmapDefinition {
        BitmapDefinition {
            file: file.to_owned(),
            height,
            ascent,
            chars: chars.iter().map(|row| row.chars().collect()).collect(),
        }
    }

    /// A provider of ready glyphs with these advances.
    fn space_provider(glyphs: &[(char, f32)]) -> LoadedProvider {
        LoadedProvider {
            glyphs: glyphs
                .iter()
                .map(|&(ch, advance)| (ch, ProviderGlyph::ready(space_glyph(advance))))
                .collect(),
            backing: ProviderBacking::None,
        }
    }

    /// A map of `providers` whose font `sets` each list theirs, first match
    /// first.
    fn map_with(providers: Vec<LoadedProvider>, sets: &[(&str, &[usize])]) -> GlyphMap {
        let mut store = GlyphStore::new(u32::MAX);
        let missing_glyph = append_missing_glyph(&mut store).unwrap();
        let font_sets = sets
            .iter()
            .map(|&(id, ids)| {
                let resolved: Vec<_> = ids
                    .iter()
                    .map(|&provider_id| ResolvedProvider {
                        provider_id,
                        filter: FontFilter::default(),
                    })
                    .collect();
                (id.to_owned(), build_font_set(&providers, &resolved))
            })
            .collect();
        GlyphMap {
            font_sets,
            providers,
            store: RefCell::new(store),
            missing_glyph,
            cell_h: 8,
        }
    }

    /// The first texel queued for `glyph`'s upload.
    fn uploaded_texel(map: &mut GlyphMap, glyph: GlyphInfo) -> Vec<u8> {
        let (bytes, uploads) = map.pending_uploads();
        let upload = uploads
            .iter()
            .find(|upload| {
                (upload.colored, upload.layer, upload.x, upload.y)
                    == (
                        glyph.colored,
                        glyph.atlas_layer,
                        glyph.atlas_x,
                        glyph.atlas_y,
                    )
            })
            .unwrap();
        let bytes_per_pixel = if glyph.colored { 4 } else { 1 };
        bytes[upload.offset..upload.offset + bytes_per_pixel].to_vec()
    }

    #[test]
    fn provider_input_budgets_reject_oversized_metadata() {
        assert!(
            validate_unihex_archive_header(MAX_UNIHEX_ZIP_BYTES, MAX_UNIHEX_ZIP_ENTRIES).is_ok()
        );
        assert!(validate_unihex_archive_header(MAX_UNIHEX_ZIP_BYTES + 1, 1).is_err());
        assert!(validate_unihex_archive_header(1, MAX_UNIHEX_ZIP_ENTRIES + 1).is_err());

        assert_eq!(
            decoded_rgba_bytes(4096, 4096),
            Some(MAX_BITMAP_DECODED_BYTES)
        );
        assert!(decoded_rgba_bytes(u32::MAX, u32::MAX).is_none());
        assert!(decoded_rgba_bytes(4097, 4096).unwrap() > MAX_BITMAP_DECODED_BYTES);
    }

    #[test]
    fn bounded_file_reader_rejects_input_past_limit() {
        let fixture = Fixture::new();
        fixture.write("assets/minecraft/budget", b"12345");
        let path = fixture
            .context()
            .sources
            .resolve(&ResourceId::new("minecraft:budget").unwrap())
            .unwrap();
        assert_eq!(read_file_bounded(&path, 5, "test").unwrap(), b"12345");
        assert!(read_file_bounded(&path, 4, "test").is_err());
    }

    #[test]
    fn unihex_line_reader_rejects_oversized_line_before_growing_buffer() {
        let mut bytes = vec![b'A'; MAX_UNIHEX_LINE_BYTES + 1];
        bytes.push(b'\n');
        let mut reader = Cursor::new(bytes);
        let mut line = Vec::with_capacity(64);
        let mut entry_bytes = 0;
        let mut total_bytes = 0;
        assert!(
            read_unihex_line_bounded(
                &mut reader,
                &mut line,
                "oversized.hex",
                1,
                &mut entry_bytes,
                &mut total_bytes,
            )
            .is_err()
        );
        assert!(line.len() <= MAX_UNIHEX_LINE_BYTES);
    }

    #[test]
    fn unihex_provider_uses_vanilla_two_x_oversample_metrics() {
        let bitmap = "0FF0".repeat(16);
        let mut parsed = HashMap::new();
        parse_unihex_text(&format!("2603:{bitmap}\n"), &mut parsed).unwrap();
        let (rows, bit_width) = parsed[&0x2603];
        assert_eq!(bit_width, 16);
        let (left, right) = calculate_unihex_bounds(&rows, bit_width);
        assert_eq!((left, right), (4, 11));

        let glyph = UnihexGlyph {
            ch: '☃',
            rows,
            left,
            right,
        };
        let info = unihex_glyph_info((2, 13, 29), &glyph);
        assert_eq!((info.pixel_w, info.pixel_h), (8, 16));
        assert_eq!((info.draw_w, info.draw_h), (4.0, 8.0));
        assert_eq!(info.advance, 5.0);
        assert_eq!(info.bold_offset, 0.5);
        assert_eq!(info.shadow_offset, 0.5);
    }

    /// An odd-width glyph's advance stays whole, so obfuscation's same-width
    /// swap never moves the pen.
    #[test]
    fn unihex_advance_rounds_an_odd_width_down() {
        let glyph = UnihexGlyph {
            ch: 'a',
            rows: [0; 16],
            left: 0,
            right: 6,
        };
        assert_eq!(glyph.metrics().advance, 4.0);
    }

    #[test]
    fn unihex_override_ranges_follow_the_vanilla_codec() {
        let range = |from: u32, to: u32| serde_json::json!([{ "from": from, "to": to, "left": 0, "right": 7 }]);
        assert!(parse_unihex_overrides(Some(&range(1, 2))).is_ok());
        assert!(parse_unihex_overrides(Some(&range(2, 2))).is_err());
        assert!(parse_unihex_overrides(Some(&serde_json::json!([{ "from": 1 }]))).is_err());
    }

    #[test]
    fn font_filters_follow_runtime_uniform_and_japanese_options() {
        let any = FontFilter::default();
        for uniform in [false, true] {
            for japanese_variants in [false, true] {
                assert!(any.active(FontOptions {
                    uniform,
                    japanese_variants,
                }));
            }
        }

        let uniform = FontFilter {
            uniform: Some(true),
            japanese_variants: None,
        };
        assert!(uniform.active(FontOptions {
            uniform: true,
            japanese_variants: false,
        }));
        assert!(!uniform.active(FontOptions::default()));

        let jp_false = FontFilter {
            uniform: None,
            japanese_variants: Some(false),
        };
        assert!(jp_false.active(FontOptions::default()));
        assert!(!jp_false.active(FontOptions {
            uniform: false,
            japanese_variants: true,
        }));

        let inner = FontFilter {
            uniform: Some(false),
            japanese_variants: Some(true),
        };
        let outer = FontFilter {
            uniform: Some(true),
            japanese_variants: None,
        };
        assert_eq!(
            outer.merge(inner).uniform,
            Some(true),
            "reference filter must override the referenced provider"
        );
        assert_eq!(outer.merge(inner).japanese_variants, Some(true));
    }

    #[test]
    fn required_default_font_fails_closed_when_reference_is_missing() {
        let fixture = Fixture::new();
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            r#"{"providers":[{"type":"reference","id":"example:missing"}]}"#,
        );
        assert!(fixture.load().is_err());
    }

    /// A font that only references `id`.
    fn reference(id: &str) -> Vec<UnresolvedProvider> {
        vec![UnresolvedProvider::Reference {
            id: id.to_owned(),
            filter: FontFilter::default(),
        }]
    }

    #[test]
    fn font_reference_cycles_and_missing_targets_reject_the_bundle() {
        let unresolved = HashMap::from([
            ("example:a".to_owned(), reference("example:b")),
            ("example:b".to_owned(), reference("example:a")),
            (
                "example:missing-wrapper".to_owned(),
                reference("example:not-present"),
            ),
        ]);
        let mut cache = HashMap::new();
        assert!(resolve_font_providers("example:a", &unresolved, &mut cache).is_err());
        assert!(
            resolve_font_providers("example:missing-wrapper", &unresolved, &mut cache).is_err()
        );
    }

    /// Resolves `example:top`, failing if it takes anywhere near quadratic
    /// time.
    fn resolve_top_quickly(
        unresolved: &HashMap<String, Vec<UnresolvedProvider>>,
    ) -> Vec<ResolvedProvider> {
        let start = std::time::Instant::now();
        let resolved = resolve_font_providers("example:top", unresolved, &mut HashMap::new());
        assert!(start.elapsed() < std::time::Duration::from_secs(5));
        resolved.unwrap()
    }

    /// A font with tens of thousands of references resolves in linear time.
    #[test]
    fn wide_fonts_resolve() {
        let mut unresolved = HashMap::new();
        let mut top = Vec::new();
        for i in 0..40_000 {
            let id = format!("example:{i}");
            top.extend(reference(&id));
            unresolved.insert(id, Vec::new());
        }
        unresolved.insert("example:top".to_owned(), top);
        assert!(resolve_top_quickly(&unresolved).is_empty());
    }

    /// A font referencing one large font thousands of times builds it once.
    #[test]
    fn repeated_references_to_a_large_font_resolve() {
        let large = (0..20_000)
            .map(|provider_id| UnresolvedProvider::Loaded {
                provider_id,
                filter: FontFilter::default(),
            })
            .collect();
        let unresolved = HashMap::from([
            ("example:large".to_owned(), large),
            (
                "example:top".to_owned(),
                (0..20_000)
                    .flat_map(|_| reference("example:large"))
                    .collect(),
            ),
        ]);
        assert_eq!(resolve_top_quickly(&unresolved).len(), 20_000);
    }

    /// A reference chain resolves however deep it goes, without recursing.
    #[test]
    fn deep_reference_chains_resolve() {
        let mut unresolved = HashMap::from([("example:0".to_owned(), Vec::new())]);
        for level in 1..=100_000 {
            unresolved.insert(
                format!("example:{level}"),
                reference(&format!("example:{}", level - 1)),
            );
        }
        let resolved = resolve_font_providers("example:100000", &unresolved, &mut HashMap::new());
        assert!(resolved.unwrap().is_empty());
    }

    /// Fonts that each reference the one below twice would double per level
    /// in vanilla; they load as the single chain, and a font with thousands
    /// of its own providers loads whole.
    #[test]
    fn repeated_references_load_once() {
        let fixture = Fixture::new();
        let direct: Vec<_> = (0x4E00..0x5600)
            .filter_map(char::from_u32)
            .map(|ch| serde_json::json!({"type": "space", "advances": {ch.to_string(): 3.0}}))
            .collect();
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            serde_json::to_vec(&serde_json::json!({ "providers": direct })).unwrap(),
        );
        fixture.write("jar_assets/example/font/level0.json", DEFAULT_SPACE);
        for level in 1..=40 {
            let below = serde_json::json!({"type": "reference", "id": format!("example:level{}", level - 1)});
            fixture.write(
                format!("jar_assets/example/font/level{level}.json"),
                serde_json::to_vec(&serde_json::json!({ "providers": [below, below] })).unwrap(),
            );
        }
        let map = fixture.load().unwrap();
        assert_eq!(map.font_sets["minecraft:default"].glyphs.len(), 0x800);
        assert_eq!(map.font_sets["example:level40"].glyphs.len(), 1);
        assert_eq!(map.glyph('A', Some("example:level40")).advance, 5.0);
    }

    #[test]
    fn a_full_atlas_renders_missing_and_keeps_room_for_smaller_glyphs() {
        let fixture = Fixture::new();
        fixture.write_png(
            "jar_assets/minecraft/textures/font/big.png",
            &image::RgbaImage::new(256, 256),
        );
        fixture.write_png(
            "jar_assets/minecraft/textures/font/small.png",
            &image::RgbaImage::from_pixel(8, 8, image::Rgba([255, 0, 0, 255])),
        );
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            r#"{"providers":[
                {"type":"bitmap","file":"minecraft:font/small.png","ascent":7,"chars":["S"]},
                {"type":"bitmap","file":"minecraft:font/big.png","ascent":7,"chars":["B"]},
                {"type":"bitmap","file":"minecraft:font/small.png","ascent":7,"chars":["T"]}
            ]}"#,
        );
        // One colored page: S takes a corner, so the page-sized B no longer
        // fits, yet T still packs beside S.
        let map = GlyphMap::load(
            FontSources {
                resources: &fixture.resources(&[]),
                options: FontOptions::default(),
            },
            1,
        )
        .unwrap();
        assert!(map.glyph('S', None).colored);
        let b = map.glyph('B', None);
        assert_eq!((b.pixel_w, b.advance), (5, 6.0), "B renders as MISSING");
        let t = map.glyph('T', None);
        assert!(t.colored && t.atlas_x >= 8);
    }

    #[test]
    fn uvs_are_nudged_a_hundredth_of_a_texel_inward() {
        let glyph = GlyphInfo {
            atlas_x: 8,
            atlas_y: 16,
            pixel_w: 5,
            pixel_h: 8,
            ..space_glyph(6.0)
        };
        let size = GLYPH_ATLAS_SIZE as f32;
        assert_eq!(
            glyph.uv_bounds(),
            [8.01 / size, 16.01 / size, 12.99 / size, 23.99 / size]
        );
    }

    #[test]
    fn atlas_packer_refuses_layers_beyond_budget() {
        let mut packer = AtlasPacker::new();
        packer.place(GLYPH_ATLAS_SIZE, GLYPH_ATLAS_SIZE, 2).unwrap();
        packer.place(GLYPH_ATLAS_SIZE, GLYPH_ATLAS_SIZE, 2).unwrap();
        assert!(
            packer
                .place(GLYPH_ATLAS_SIZE, GLYPH_ATLAS_SIZE, 2)
                .is_none()
        );
    }

    #[test]
    fn bitmap_duplicate_codepoint_uses_last_declared_cell() {
        let fixture = Fixture::new();
        let mut image = image::RgbaImage::new(16, 8);
        for y in 0..8 {
            image.put_pixel(0, y, image::Rgba([255, 0, 0, 255]));
            for x in 8..16 {
                image.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            }
        }
        fixture.write_png("example/textures/font/duplicate.png", &image);
        let loaded = load_bitmap_provider(
            &bitmap("example:font/duplicate.png", &["AA"], 8, 7),
            &fixture.context(),
        )
        .unwrap();
        let mut map = map_with(vec![loaded], &[(DEFAULT_FONT, &[0])]);
        let glyph = map.glyph('A', None);
        assert_eq!(glyph.advance, 9.0, "last 8px-wide cell must win");
        assert_eq!(uploaded_texel(&mut map, glyph), [0, 0, 255, 255]);
    }

    #[test]
    fn bitmap_grid_floors_a_texture_that_does_not_divide_evenly() {
        let fixture = Fixture::new();
        fixture.write_png(
            "example/textures/font/uneven.png",
            &image::RgbaImage::new(130, 8),
        );
        let loaded = load_bitmap_provider(
            &bitmap("example:font/uneven.png", &["ABCDEFGHIJKLMNOP"], 8, 7),
            &fixture.context(),
        )
        .unwrap();
        let map = map_with(vec![loaded], &[(DEFAULT_FONT, &[0])]);
        assert_eq!(map.glyph('A', None).pixel_w, 8);
    }

    #[test]
    fn bitmap_cell_larger_than_a_font_page_renders_missing_when_baked() {
        let fixture = Fixture::new();
        let mut image = image::RgbaImage::new(257, 8);
        for x in 0..3 {
            image.put_pixel(x, 0, image::Rgba([255, 255, 255, 255]));
        }
        fixture.write_png("jar_assets/minecraft/textures/font/huge.png", &image);
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            r#"{"providers":[
                {"type":"bitmap","file":"minecraft:font/huge.png","ascent":7,"chars":["A"]}
            ]}"#,
        );
        let resources = fixture.resources(&[]);
        let sources = FontSources {
            resources: &resources,
            options: FontOptions::default(),
        };
        // Unbaked, it keeps its own advance, as obfuscation buckets it.
        let loaded = load_bitmap_provider(
            &bitmap("minecraft:font/huge.png", &["A"], 8, 7),
            &LoadContext { sources },
        )
        .unwrap();
        assert_eq!(loaded.glyphs[&'A'].metrics.advance, 4.0);
        let map = GlyphMap::load(sources, 16).unwrap();
        let a = map.glyph('A', None);
        assert_eq!((a.pixel_w, a.advance), (5, 6.0), "A bakes to MISSING");
    }

    #[test]
    fn accented_provider_keeps_vanilla_twelve_pixel_geometry() {
        let fixture = Fixture::new();
        let mut image = image::RgbaImage::new(9, 12);
        for y in 0..12 {
            for x in 0..5 {
                image.put_pixel(x, y, image::Rgba([255, 255, 255, 255]));
            }
        }
        fixture.write_png("example/textures/font/accented.png", &image);
        let loaded = load_bitmap_provider(
            &bitmap("example:font/accented.png", &["Á"], 12, 10),
            &fixture.context(),
        )
        .unwrap();
        let glyph = map_with(vec![loaded], &[(DEFAULT_FONT, &[0])]).glyph('Á', None);
        assert_eq!((glyph.pixel_w, glyph.pixel_h), (9, 12));
        assert_eq!((glyph.draw_w, glyph.draw_h), (9.0, 12.0));
        assert_eq!(glyph.top, -3.0);
        assert_eq!(glyph.advance, 6.0);
    }

    #[test]
    fn first_provider_in_a_font_wins() {
        let fixture = Fixture::new();
        let mut first = image::RgbaImage::new(8, 8);
        first.put_pixel(1, 0, image::Rgba([255, 255, 255, 255]));
        let mut second = image::RgbaImage::new(8, 8);
        second.put_pixel(6, 0, image::Rgba([255, 255, 255, 255]));
        fixture.write_png("jar_assets/minecraft/textures/font/first.png", &first);
        fixture.write_png("jar_assets/minecraft/textures/font/second.png", &second);
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            r#"{"providers":[
                {"type":"bitmap","file":"minecraft:font/first.png","ascent":7,"chars":["X"]},
                {"type":"bitmap","file":"minecraft:font/second.png","ascent":7,"chars":["X"]}
            ]}"#,
        );
        let map = fixture.load().unwrap();
        assert_eq!(map.glyph('X', None).advance, 3.0);
    }

    #[test]
    fn failing_provider_rejects_its_font_and_bad_file_is_skipped() {
        let fixture = Fixture::new();
        fixture.write("jar_assets/minecraft/font/default.json", DEFAULT_SPACE);
        fixture.write(
            "jar_assets/example/font/broken.json",
            r#"{"providers":[
                {"type":"space","advances":{"B":7.0}},
                {"type":"bitmap","file":"example:font/missing.png","ascent":7,"chars":["C"]}
            ]}"#,
        );
        fixture.write(
            "jar_assets/example/font/mixed.json",
            r#"{"providers":[{"type":"space","advances":{"B":7.0}}]}"#,
        );
        let pack = fixture.root.join("instance/resourcepacks/bad");
        std::fs::create_dir_all(pack.join("assets/example/font")).unwrap();
        std::fs::write(
            pack.join("pack.mcmeta"),
            r#"{"pack":{"pack_format":55,"description":"bad"}}"#,
        )
        .unwrap();
        std::fs::write(
            pack.join("assets/example/font/mixed.json"),
            r#"{"providers":[{"type":"bogus"},{"type":"space","advances":{"B":9.0}}]}"#,
        )
        .unwrap();
        let resources = fixture.resources(&[pack]);

        let map = GlyphMap::load(
            FontSources {
                resources: &resources,
                options: FontOptions::default(),
            },
            u32::MAX,
        )
        .unwrap();
        assert!(!map.font_sets.contains_key("example:broken"));
        assert_eq!(map.glyph('B', Some("example:mixed")).advance, 7.0);
    }

    #[test]
    fn resource_pack_stack_overrides_fonts_and_preserves_colored_bitmap_pixels() {
        let fixture = Fixture::new();
        fixture.write("jar_assets/minecraft/font/default.json", DEFAULT_SPACE);
        let cache = "instance/resourcepacks/.server_cache";
        fixture.write(
            format!("{cache}/low/assets/minecraft/font/default.json"),
            r#"{"providers":[{"type":"space","advances":{"A":3.0}}]}"#,
        );
        fixture.write(
            format!("{cache}/high/assets/minecraft/font/default.json"),
            r#"{"providers":[{"type":"space","advances":{"A":6.0}}]}"#,
        );
        fixture.write(
            format!("{cache}/high/assets/example/font/fancy.json"),
            r#"{"providers":[{"type":"space","advances":{"B":7.0}}]}"#,
        );
        fixture.write(
            format!("{cache}/high/assets/example/font/wrapper.json"),
            r#"{"providers":[{"type":"reference","id":"example:fancy"}]}"#,
        );
        let mut image = image::RgbaImage::new(8, 8);
        image.put_pixel(0, 0, image::Rgba([10, 20, 30, 255]));
        fixture.write_png(
            format!("{cache}/high/assets/example/textures/font/color.png"),
            &image,
        );
        fixture.write(
            format!("{cache}/high/assets/example/font/color.json"),
            r#"{"providers":[{"type":"bitmap","file":"example:font/color.png","ascent":7,"chars":["X"]}]}"#,
        );

        let packs = [
            fixture.root.join(format!("{cache}/low")),
            fixture.root.join(format!("{cache}/high")),
        ];
        let load = |packs: &[PathBuf]| {
            GlyphMap::load(
                FontSources {
                    resources: &fixture.resources(packs),
                    options: FontOptions::default(),
                },
                u32::MAX,
            )
            .unwrap()
        };
        let mut map = load(&packs);
        assert_eq!(map.glyph('A', None).advance, 6.0);
        assert_eq!(map.glyph('B', Some("example:fancy")).advance, 7.0);
        assert_eq!(map.glyph('B', Some("example:wrapper")).advance, 7.0);
        let colored = map.glyph('X', Some("example:color"));
        assert!(colored.colored);
        assert_eq!(uploaded_texel(&mut map, colored), [10, 20, 30, 255]);

        let reloaded = load(&[]);
        assert_eq!(reloaded.glyph('A', None).advance, 5.0);
        assert!(!reloaded.font_sets.contains_key("example:fancy"));
    }

    #[test]
    fn alt_font_missing_codepoint_uses_special_missing_box() {
        let map = map_with(
            vec![space_provider(&[('1', 5.0)]), space_provider(&[(' ', 4.0)])],
            &[(DEFAULT_FONT, &[0]), ("minecraft:alt", &[1])],
        );

        assert_eq!(map.glyph('1', None).pixel_w, 0);
        let alt_digit = map.glyph('1', Some("minecraft:alt"));
        assert_eq!((alt_digit.pixel_w, alt_digit.pixel_h), (5, 8));
        assert_eq!(alt_digit.advance, 6.0);
        assert_eq!(map.glyph(' ', Some("minecraft:alt")).advance, 4.0);
    }

    #[test]
    fn obfuscation_follows_vanilla_glyphs_by_width() {
        let mut map = map_with(
            vec![
                space_provider(&[('n', -1.0), ('a', 6.0), ('f', 40.0), ('g', 40.0)]),
                space_provider(&[('f', 6.0)]),
            ],
            &[(DEFAULT_FONT, &[0, 1])],
        );
        let set = &map.font_sets[DEFAULT_FONT];
        assert_eq!(set.obfuscation_glyphs[&-1], ['n']);
        assert_eq!(set.obfuscation_glyphs[&40], ['f', 'g']);

        map.missing_glyph = space_glyph(123.0);
        // A fishy first glyph picks the next non-fishy one, or MISSING.
        let set = map.font_set(None);
        assert_eq!(map.random_glyph(40, set, |_| 0).advance, 6.0);
        assert_eq!(map.random_glyph(40, set, |_| 1).advance, 123.0);
        assert_eq!(map.random_glyph(6, set, |_| 0).advance, 6.0);
        assert_eq!(map.random_glyph(99, set, |_| 0).advance, 123.0);
    }

    #[test]
    fn glyphs_stitch_on_first_use_into_pages_shared_by_references() {
        let fixture = Fixture::new();
        let mut sheet = image::RgbaImage::new(640, 128);
        for cell in 0..5u32 {
            sheet.put_pixel(cell * 128, 0, image::Rgba([cell as u8 + 1, 200, 100, 255]));
        }
        fixture.write_png("jar_assets/minecraft/textures/font/tiles.png", &sheet);
        fixture.write(
            "jar_assets/minecraft/font/default.json",
            r#"{"providers":[
                {"type":"bitmap","file":"minecraft:font/tiles.png","height":8,"ascent":7,"chars":["ABCDE"]}
            ]}"#,
        );
        fixture.write(
            "jar_assets/example/font/alias.json",
            r#"{"providers":[{"type":"reference","id":"minecraft:default"}]}"#,
        );

        let mut map = fixture.load().unwrap();
        // Only MISSING is stitched up front.
        assert_eq!(map.pending_uploads().1.len(), 1);
        assert_eq!(map.wanted_layers(true), 1);
        map.clear_uploads([1, 1]);

        // Four 128px glyphs fill colored page 0.
        for ch in ['A', 'B', 'C', 'D'] {
            assert_eq!(map.glyph(ch, None).atlas_layer, 0);
        }
        assert_eq!(map.pending_uploads().1.len(), 4);

        // A font referencing the same provider reuses its rects.
        assert_eq!(map.glyph('A', Some("example:alias")).atlas_layer, 0);
        assert_eq!(map.pending_uploads().1.len(), 4);

        // The fifth opens page 1, so the GPU array needs two layers.
        let e = map.glyph('E', None);
        assert_eq!(e.atlas_layer, 1);
        assert_eq!(map.wanted_layers(true), 2);

        // Until the array grows, page 1's glyphs stay queued.
        map.clear_uploads([1, 1]);
        assert_eq!(map.pending_uploads().1.len(), 1);
        assert_eq!(uploaded_texel(&mut map, e), [5, 200, 100, 255]);
        map.clear_uploads([1, 2]);
        assert!(map.pending_uploads().1.is_empty());
    }

    /// Patched FreeType renders pack fonts and older FreeType skips them.
    #[cfg(feature = "ttf-fonts")]
    #[test]
    fn ttf_provider_uses_font_prefix_list_skip_and_patched_freetype() {
        let fixture = Fixture::new();
        fixture.write("jar_assets/minecraft/font/default.json", DEFAULT_SPACE);
        fixture.write(
            "jar_assets/example/font/custom.json",
            r#"{"providers":[{"type":"ttf","file":"example:test.ttf","size":8.0,"skip":["A"]}]}"#,
        );
        fixture.write(
            "jar_assets/example/font/test.ttf",
            include_bytes!("../renderer/fonts/Montserrat-Medium.ttf"),
        );
        let map = fixture.load().unwrap();
        let library = freetype::Library::init().unwrap();
        let set = map.font_sets.get("example:custom");
        if freetype_version(&library) < MIN_PACK_FREETYPE_VERSION {
            assert!(set.is_none(), "old FreeType must never load the provider");
            return;
        }
        let set = set.unwrap();
        assert!(!set.glyphs.contains_key(&'A'), "list-form skip must apply");
        let b = map.glyph('B', Some("example:custom"));
        assert!(b.advance > 0.0 && b.pixel_w > 0 && b.pixel_h > 0 && !b.colored);
    }
}
