//! Low-RAM data-driven registry crate for TerraFirmaGreg-Modern on Android and
//! desktop.
//!
//! Stores extracted textures, blocks, items, models, and worldgen metadata in
//! compact `Copy` tables backed by a single deduplicated UTF-8 string arena.

pub mod assets;
pub mod bin_codec;
pub mod intern;
pub mod worldgen;

use std::fs;
use std::path::Path;

pub use assets::{
    BLOCK_FLAG_HAS_BLOCKSTATE, BLOCK_FLAG_KUBEJS_OVERRIDE, BLOCK_FLAG_KUBEJS_STARTUP, BlockEntry,
    BlockStateJson, ITEM_FLAG_HAS_MODEL, ITEM_FLAG_KUBEJS_OVERRIDE, ITEM_FLAG_KUBEJS_STARTUP,
    ItemEntry, MODEL_FLAG_GUI_LIGHT_FRONT, MODEL_FLAG_HAS_OVERRIDES, MODEL_FLAG_IS_BLOCK,
    MODEL_FLAG_KUBEJS_OVERRIDE, ModelEntry, ModelJson, TEX_FLAG_ANIMATED, TEX_FLAG_KUBEJS_OVERRIDE,
    TextureEntry, normalize_rl, parse_png_dimensions, resolve_texture_ref,
};
pub use intern::{InternedId, StringPool, StringPoolBuilder};
use serde::Serialize;
use thiserror::Error;
pub use worldgen::{
    BiomeEffectsSpec, BiomeSpec, ConfiguredFeatureSpec, DimensionTypeSpec, NoiseSettingsSpec,
    NoiseShapeSpec, PlacedFeatureSpec, WG_FLAG_KUBEJS_OVERRIDE, WorldgenEntry, WorldgenKind,
};

#[derive(Debug, Error)]
pub enum TfgDataError {
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("corrupt TFGP binary index: {0}")]
    CorruptBinary(&'static str),
    #[error("unsupported TFGP index version: {0}")]
    UnsupportedVersion(u32),
}

/// Memory footprint report for a loaded [`TfgIndex`].
#[derive(Debug, Clone, Copy, Serialize)]
pub struct MemoryStats {
    pub strings_bytes: usize,
    pub textures_bytes: usize,
    pub blocks_bytes: usize,
    pub block_model_refs_bytes: usize,
    pub items_bytes: usize,
    pub models_bytes: usize,
    pub model_texture_refs_bytes: usize,
    pub worldgen_bytes: usize,
    pub total_heap_bytes: usize,
}

/// Complete compact Phase 1 asset and worldgen registry for a TFG-Modern pack.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TfgIndex {
    pub modpack_version: String,
    pub minecraft_version: String,
    pub strings: StringPool,
    pub textures: Vec<TextureEntry>,
    pub blocks: Vec<BlockEntry>,
    pub block_model_refs: Vec<InternedId>,
    pub items: Vec<ItemEntry>,
    pub models: Vec<ModelEntry>,
    pub model_texture_refs: Vec<(InternedId, InternedId)>,
    pub worldgen: Vec<WorldgenEntry>,
}

impl TfgIndex {
    pub fn to_bytes(&self) -> Vec<u8> {
        bin_codec::encode(self)
    }

    pub fn from_bytes(bytes: &[u8]) -> Result<Self, TfgDataError> {
        bin_codec::decode(bytes)
    }

    pub fn save_to_file(&self, path: &Path) -> Result<(), TfgDataError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        fs::write(path, self.to_bytes())?;
        Ok(())
    }

    pub fn load_from_file(path: &Path) -> Result<Self, TfgDataError> {
        let bytes = fs::read(path)?;
        Self::from_bytes(&bytes)
    }

    pub fn memory_stats(&self) -> MemoryStats {
        let strings_bytes = self.strings.heap_bytes();
        let textures_bytes = self.textures.len() * size_of::<TextureEntry>();
        let blocks_bytes = self.blocks.len() * size_of::<BlockEntry>();
        let block_model_refs_bytes = self.block_model_refs.len() * size_of::<InternedId>();
        let items_bytes = self.items.len() * size_of::<ItemEntry>();
        let models_bytes = self.models.len() * size_of::<ModelEntry>();
        let model_texture_refs_bytes =
            self.model_texture_refs.len() * size_of::<(InternedId, InternedId)>();
        let worldgen_bytes = self.worldgen.len() * size_of::<WorldgenEntry>();
        let total_heap_bytes = strings_bytes
            + textures_bytes
            + blocks_bytes
            + block_model_refs_bytes
            + items_bytes
            + models_bytes
            + model_texture_refs_bytes
            + worldgen_bytes;
        MemoryStats {
            strings_bytes,
            textures_bytes,
            blocks_bytes,
            block_model_refs_bytes,
            items_bytes,
            models_bytes,
            model_texture_refs_bytes,
            worldgen_bytes,
            total_heap_bytes,
        }
    }

    #[inline]
    pub fn str(&self, id: InternedId) -> Option<&str> {
        self.strings.get(id)
    }

    #[inline]
    pub fn block_models(&self, block: &BlockEntry) -> &[InternedId] {
        let start = block.model_refs_start as usize;
        let end = start + block.model_refs_len as usize;
        &self.block_model_refs[start..end]
    }

    #[inline]
    pub fn model_textures(&self, model: &ModelEntry) -> &[(InternedId, InternedId)] {
        let start = model.tex_pairs_start as usize;
        let end = start + model.tex_pairs_len as usize;
        &self.model_texture_refs[start..end]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn string_pool_deduplicates_and_round_trips() {
        let mut builder = StringPoolBuilder::new();
        let a = builder.intern("tfc:block/rock/raw/granite");
        let b = builder.intern("gtceu:block/casings/solid/machine_casing_steel");
        let c = builder.intern("tfc:block/rock/raw/granite");
        assert_eq!(a, c);
        assert_ne!(a, b);
        let pool = builder.finish();
        assert_eq!(pool.len(), 2);
        assert_eq!(pool.get(a), Some("tfc:block/rock/raw/granite"));
        assert_eq!(
            pool.get(b),
            Some("gtceu:block/casings/solid/machine_casing_steel")
        );
        assert_eq!(pool.get(InternedId::NONE), None);
    }

    #[test]
    fn blockstate_variants_and_multipart_parse() {
        let json = r#"{
            "variants": {
                "facing=north": {"model": "tfc:block/anvil"},
                "facing=south": [{"model": "tfc:block/anvil", "y": 180}, {"model": "block/stone"}]
            },
            "multipart": [
                {"when": {"up": "true"}, "apply": {"model": "tfc:block/wall_post"}}
            ]
        }"#;
        let parsed: BlockStateJson = serde_json::from_str(json).expect("valid blockstate");
        let refs = parsed.referenced_models();
        assert_eq!(refs.len(), 3);
        assert!(refs.contains(&"tfc:block/anvil".to_owned()));
        assert!(refs.contains(&"minecraft:block/stone".to_owned()));
        assert!(refs.contains(&"tfc:block/wall_post".to_owned()));
    }

    #[test]
    fn model_texture_resolution_follows_parent_and_guards_cycles() {
        let models = std::collections::HashMap::from([
            (
                "tfc:block/ore".to_owned(),
                (
                    Some("minecraft:block/cube_all".to_owned()),
                    vec![("tex".to_owned(), "#base".to_owned())],
                ),
            ),
            (
                "minecraft:block/cube_all".to_owned(),
                (
                    None,
                    vec![("base".to_owned(), "tfc:block/rock/raw/granite".to_owned())],
                ),
            ),
            (
                "tfc:block/cycle_a".to_owned(),
                (
                    Some("tfc:block/cycle_b".to_owned()),
                    vec![("all".to_owned(), "#all".to_owned())],
                ),
            ),
            (
                "tfc:block/cycle_b".to_owned(),
                (
                    Some("tfc:block/cycle_a".to_owned()),
                    vec![("all".to_owned(), "#all".to_owned())],
                ),
            ),
        ]);
        let resolved = resolve_texture_ref("tfc:block/ore", "#tex", |id| models.get(id).cloned());
        assert_eq!(resolved.as_deref(), Some("tfc:block/rock/raw/granite"));
        let cycle = resolve_texture_ref("tfc:block/cycle_a", "#all", |id| models.get(id).cloned());
        assert_eq!(cycle, None);
    }

    #[test]
    fn worldgen_path_classification_and_specs() {
        assert_eq!(
            WorldgenKind::classify_data_path("worldgen/biome/mars/martian_wastes.json"),
            Some((WorldgenKind::Biome, "mars/martian_wastes"))
        );
        assert_eq!(
            WorldgenKind::classify_data_path("tfc/worldgen/rock_layer/granite.json"),
            Some((WorldgenKind::TfcRockLayer, "granite"))
        );
        assert_eq!(
            WorldgenKind::classify_data_path("recipes/smelting.json"),
            None
        );

        let ns: NoiseSettingsSpec = serde_json::from_str(
            r#"{"sea_level":63,"noise":{"min_y":-64,"height":384,"size_horizontal":1,"size_vertical":2}}"#,
        )
        .expect("valid noise settings");
        assert_eq!(ns.sea_level, 63);
        assert_eq!(ns.noise.min_y, -64);
        assert_eq!(ns.noise.height, 384);
    }

    #[test]
    fn binary_index_round_trip_and_checksum() {
        let mut pool = StringPoolBuilder::new();
        let mod_tfc = pool.intern("tfc");
        let tex_id = pool.intern("tfc:block/rock/raw/granite");
        let blk_id = pool.intern("tfc:rock/raw/granite");
        let model_id = pool.intern("tfc:block/rock/raw/granite");
        let key_all = pool.intern("all");
        let wg_id = pool.intern("tfc:overworld");

        let index = TfgIndex {
            modpack_version: "0.13.21".to_owned(),
            minecraft_version: "1.20.1".to_owned(),
            strings: pool.finish(),
            textures: vec![TextureEntry {
                id: tex_id,
                source_mod: mod_tfc,
                width: 16,
                height: 16,
                byte_size: 412,
                sha256_prefix: 0x1234_5678_9abc_def0,
                flags: TEX_FLAG_ANIMATED,
            }],
            blocks: vec![BlockEntry {
                id: blk_id,
                source_mod: mod_tfc,
                variant_count: 1,
                multipart_rules: 0,
                model_refs_start: 0,
                model_refs_len: 1,
                flags: BLOCK_FLAG_HAS_BLOCKSTATE,
            }],
            block_model_refs: vec![model_id],
            items: vec![ItemEntry {
                id: blk_id,
                source_mod: mod_tfc,
                model_id,
                flags: ITEM_FLAG_HAS_MODEL,
            }],
            models: vec![ModelEntry {
                id: model_id,
                source_mod: mod_tfc,
                parent: InternedId::NONE,
                tex_pairs_start: 0,
                tex_pairs_len: 1,
                element_count: 1,
                flags: MODEL_FLAG_IS_BLOCK,
            }],
            model_texture_refs: vec![(key_all, tex_id)],
            worldgen: vec![WorldgenEntry {
                id: wg_id,
                source_mod: mod_tfc,
                kind: WorldgenKind::Dimension,
                byte_size: 512,
                flags: 0,
            }],
        };

        let encoded = index.to_bytes();
        let decoded = TfgIndex::from_bytes(&encoded).expect("valid TFGP binary");
        assert_eq!(index, decoded);
        assert!(decoded.memory_stats().total_heap_bytes < 512);

        let mut corrupted = encoded;
        let last = corrupted.len() - 1;
        corrupted[last] ^= 0xFF;
        assert!(TfgIndex::from_bytes(&corrupted).is_err());
    }

    #[test]
    fn png_header_dimensions() {
        let mut png = vec![0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];
        png.extend_from_slice(&13u32.to_be_bytes());
        png.extend_from_slice(b"IHDR");
        png.extend_from_slice(&32u32.to_be_bytes());
        png.extend_from_slice(&64u32.to_be_bytes());
        assert_eq!(parse_png_dimensions(&png), Some((32, 64)));
    }
}
