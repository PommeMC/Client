//! Compact asset registry entries and Minecraft JSON parsers for textures,
//! blockstates, blocks, items, and models.

use std::collections::{BTreeMap, HashSet};

use serde::Deserialize;

use crate::intern::InternedId;

pub const TEX_FLAG_ANIMATED: u8 = 1 << 0;
pub const TEX_FLAG_KUBEJS_OVERRIDE: u8 = 1 << 1;

pub const BLOCK_FLAG_HAS_BLOCKSTATE: u8 = 1 << 0;
pub const BLOCK_FLAG_KUBEJS_STARTUP: u8 = 1 << 1;
pub const BLOCK_FLAG_KUBEJS_OVERRIDE: u8 = 1 << 2;

pub const ITEM_FLAG_HAS_MODEL: u8 = 1 << 0;
pub const ITEM_FLAG_KUBEJS_STARTUP: u8 = 1 << 1;
pub const ITEM_FLAG_KUBEJS_OVERRIDE: u8 = 1 << 2;

pub const MODEL_FLAG_IS_BLOCK: u8 = 1 << 0;
pub const MODEL_FLAG_GUI_LIGHT_FRONT: u8 = 1 << 1;
pub const MODEL_FLAG_HAS_OVERRIDES: u8 = 1 << 2;
pub const MODEL_FLAG_KUBEJS_OVERRIDE: u8 = 1 << 3;

/// Compact metadata record for one texture PNG (decoded lazily on demand).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TextureEntry {
    pub id: InternedId,
    pub source_mod: InternedId,
    pub width: u16,
    pub height: u16,
    pub byte_size: u32,
    pub sha256_prefix: u64,
    pub flags: u8,
}

impl TextureEntry {
    #[inline]
    pub const fn is_animated(self) -> bool {
        (self.flags & TEX_FLAG_ANIMATED) != 0
    }
}

/// Compact metadata record for one block definition or blockstate entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockEntry {
    pub id: InternedId,
    pub source_mod: InternedId,
    pub variant_count: u16,
    pub multipart_rules: u16,
    /// Slice into [`crate::TfgIndex::block_model_refs`].
    pub model_refs_start: u32,
    pub model_refs_len: u16,
    pub flags: u8,
}

/// Compact metadata record for one item definition.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemEntry {
    pub id: InternedId,
    pub source_mod: InternedId,
    /// Optional model ID (`InternedId::NONE` if registered by script with no
    /// JSON yet).
    pub model_id: InternedId,
    pub flags: u8,
}

/// Compact metadata record for one block or item model JSON.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelEntry {
    pub id: InternedId,
    pub source_mod: InternedId,
    pub parent: InternedId,
    /// Slice into [`crate::TfgIndex::model_texture_refs`].
    pub tex_pairs_start: u32,
    pub tex_pairs_len: u16,
    pub element_count: u16,
    pub flags: u8,
}

/// Parsed Minecraft blockstate JSON (`assets/<ns>/blockstates/<name>.json`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct BlockStateJson {
    #[serde(default)]
    pub variants: BTreeMap<String, ModelRefOrList>,
    #[serde(default)]
    pub multipart: Vec<MultipartRule>,
    /// Optional Forge/mod loader marker (ignored for basic counting).
    #[serde(default)]
    pub forge_marker: Option<u32>,
}

impl BlockStateJson {
    /// Collects unique model resource locations referenced by this blockstate.
    pub fn referenced_models(&self) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut out = Vec::new();
        let mut push = |m: &str| {
            let norm = normalize_rl(m);
            if seen.insert(norm.clone()) {
                out.push(norm);
            }
        };
        for entry in self.variants.values() {
            entry.for_each_model(&mut push);
        }
        for rule in &self.multipart {
            rule.apply.for_each_model(&mut push);
        }
        out
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum ModelRefOrList {
    Single(ModelVariantRef),
    List(Vec<ModelVariantRef>),
}

impl ModelRefOrList {
    fn for_each_model(&self, f: &mut impl FnMut(&str)) {
        match self {
            Self::Single(m) => {
                if let Some(name) = m.model.as_deref() {
                    f(name);
                }
            }
            Self::List(items) => {
                for m in items {
                    if let Some(name) = m.model.as_deref() {
                        f(name);
                    }
                }
            }
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelVariantRef {
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub x: i32,
    #[serde(default)]
    pub y: i32,
    #[serde(default)]
    pub uvlock: bool,
    #[serde(default)]
    pub weight: Option<u32>,
}

#[derive(Debug, Clone, Deserialize)]
pub struct MultipartRule {
    #[serde(default)]
    pub when: Option<serde_json::Value>,
    pub apply: ModelRefOrList,
}

/// Parsed Minecraft block/item model JSON (`assets/<ns>/models/**/*.json`).
#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelJson {
    #[serde(default)]
    pub parent: Option<String>,
    #[serde(default)]
    pub textures: BTreeMap<String, serde_json::Value>,
    #[serde(default)]
    pub elements: Vec<ModelElementJson>,
    #[serde(default)]
    pub overrides: Vec<serde_json::Value>,
    #[serde(default)]
    pub gui_light: Option<String>,
    #[serde(default)]
    pub loader: Option<String>,
}

impl ModelJson {
    /// Extracts simple string texture mappings, ignoring nested Forge composite
    /// objects.
    pub fn string_textures(&self) -> Vec<(String, String)> {
        self.textures
            .iter()
            .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
            .collect()
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct ModelElementJson {
    #[serde(default)]
    pub from: [f32; 3],
    #[serde(default)]
    pub to: [f32; 3],
    #[serde(default)]
    pub shade: Option<bool>,
}

/// Ensures resource locations always carry an explicit namespace (`minecraft:`
/// default).
pub fn normalize_rl(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_owned()
    } else {
        format!("minecraft:{raw}")
    }
}

/// Resolves a `#variable` texture key through a model inheritance lookup with
/// cycle protection.
pub fn resolve_texture_ref<F>(start_model: &str, key: &str, mut lookup: F) -> Option<String>
where
    F: FnMut(&str) -> Option<(Option<String>, Vec<(String, String)>)>,
{
    let mut target = key.trim_start_matches('#').to_owned();
    let mut visited_keys = HashSet::new();
    let mut visited_models = HashSet::new();
    let mut current_model = normalize_rl(start_model);

    while visited_models.insert(current_model.clone()) {
        let Some((parent, textures)) = lookup(&current_model) else {
            break;
        };
        if let Some((_, val)) = textures.iter().find(|(k, _)| k == &target) {
            if let Some(next_key) = val.strip_prefix('#') {
                if !visited_keys.insert(next_key.to_owned()) {
                    return None;
                }
                target = next_key.to_owned();
                // Restart lookup from the original model's chain if shadowed,
                // or keep walking up.
                if let Some(parent_id) = parent {
                    current_model = normalize_rl(&parent_id);
                    continue;
                }
                return None;
            }
            return Some(normalize_rl(val));
        }
        match parent {
            Some(p) => current_model = normalize_rl(&p),
            None => break,
        }
    }
    None
}

/// Parses a PNG file header (`IHDR`) to read `(width, height)` without decoding
/// pixels.
pub fn parse_png_dimensions(bytes: &[u8]) -> Option<(u16, u16)> {
    const PNG_SIG: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
    if bytes.len() < 24 || bytes[..8] != PNG_SIG || &bytes[12..16] != b"IHDR" {
        return None;
    }
    let w = u32::from_be_bytes([bytes[16], bytes[17], bytes[18], bytes[19]]);
    let h = u32::from_be_bytes([bytes[20], bytes[21], bytes[22], bytes[23]]);
    Some((
        u16::try_from(w.min(u16::MAX as u32)).unwrap_or(u16::MAX),
        u16::try_from(h.min(u16::MAX as u32)).unwrap_or(u16::MAX),
    ))
}
