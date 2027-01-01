//! Worldgen registry entries and JSON parsers covering vanilla 1.20.1,
//! Forge biome modifiers, and TerraFirmaCraft / TerraFirmaGreg custom worldgen.

use serde::Deserialize;

use crate::intern::InternedId;

pub const WG_FLAG_KUBEJS_OVERRIDE: u8 = 1 << 0;

/// Category of a worldgen JSON definition extracted from `data/<ns>/...`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(u8)]
pub enum WorldgenKind {
    DimensionType = 0,
    Dimension = 1,
    Biome = 2,
    NoiseSettings = 3,
    Noise = 4,
    DensityFunction = 5,
    ConfiguredFeature = 6,
    PlacedFeature = 7,
    ConfiguredCarver = 8,
    Structure = 9,
    StructureSet = 10,
    TemplatePool = 11,
    ProcessorList = 12,
    BiomeModifier = 13,
    WorldPreset = 14,
    FlatPreset = 15,
    TfcRockLayer = 16,
    TfcVein = 17,
    TfcClimate = 18,
    TfgCustom = 19,
}

impl WorldgenKind {
    pub const ALL: [Self; 20] = [
        Self::DimensionType,
        Self::Dimension,
        Self::Biome,
        Self::NoiseSettings,
        Self::Noise,
        Self::DensityFunction,
        Self::ConfiguredFeature,
        Self::PlacedFeature,
        Self::ConfiguredCarver,
        Self::Structure,
        Self::StructureSet,
        Self::TemplatePool,
        Self::ProcessorList,
        Self::BiomeModifier,
        Self::WorldPreset,
        Self::FlatPreset,
        Self::TfcRockLayer,
        Self::TfcVein,
        Self::TfcClimate,
        Self::TfgCustom,
    ];

    pub fn from_u8(v: u8) -> Option<Self> {
        Self::ALL.get(v as usize).copied()
    }

    pub const fn as_str(self) -> &'static str {
        match self {
            Self::DimensionType => "dimension_type",
            Self::Dimension => "dimension",
            Self::Biome => "biome",
            Self::NoiseSettings => "noise_settings",
            Self::Noise => "noise",
            Self::DensityFunction => "density_function",
            Self::ConfiguredFeature => "configured_feature",
            Self::PlacedFeature => "placed_feature",
            Self::ConfiguredCarver => "configured_carver",
            Self::Structure => "structure",
            Self::StructureSet => "structure_set",
            Self::TemplatePool => "template_pool",
            Self::ProcessorList => "processor_list",
            Self::BiomeModifier => "biome_modifier",
            Self::WorldPreset => "world_preset",
            Self::FlatPreset => "flat_level_generator_preset",
            Self::TfcRockLayer => "tfc_rock_layer",
            Self::TfcVein => "tfc_vein",
            Self::TfcClimate => "tfc_climate",
            Self::TfgCustom => "tfg_custom",
        }
    }

    /// Maps a `data/<namespace>/<rest>.json` path (after `data/<namespace>/`)
    /// to a worldgen kind.
    pub fn classify_data_path(rel_path: &str) -> Option<(Self, &str)> {
        let stripped = rel_path.strip_suffix(".json")?;
        let mappings: &[(&str, Self)] = &[
            ("dimension_type/", Self::DimensionType),
            ("dimension/", Self::Dimension),
            ("worldgen/biome/", Self::Biome),
            ("worldgen/noise_settings/", Self::NoiseSettings),
            ("worldgen/noise/", Self::Noise),
            ("worldgen/density_function/", Self::DensityFunction),
            ("worldgen/configured_feature/", Self::ConfiguredFeature),
            ("worldgen/placed_feature/", Self::PlacedFeature),
            ("worldgen/configured_carver/", Self::ConfiguredCarver),
            ("worldgen/structure/", Self::Structure),
            ("worldgen/structure_set/", Self::StructureSet),
            ("worldgen/template_pool/", Self::TemplatePool),
            ("worldgen/processor_list/", Self::ProcessorList),
            ("worldgen/world_preset/", Self::WorldPreset),
            ("worldgen/flat_level_generator_preset/", Self::FlatPreset),
            ("forge/biome_modifier/", Self::BiomeModifier),
            ("lithostitched/worldgen_modifier/", Self::BiomeModifier),
            ("tfc/worldgen/rock_layer/", Self::TfcRockLayer),
            ("tfc/worldgen/placed_vein/", Self::TfcVein),
            ("tfc/worldgen/climate/", Self::TfcClimate),
            ("tfg/worldgen/", Self::TfgCustom),
        ];
        for &(prefix, kind) in mappings {
            if let Some(name) = stripped.strip_prefix(prefix) {
                return Some((kind, name));
            }
        }
        None
    }
}

/// Compact metadata record for one extracted worldgen JSON entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldgenEntry {
    pub id: InternedId,
    pub source_mod: InternedId,
    pub kind: WorldgenKind,
    pub byte_size: u32,
    pub flags: u8,
}

/// Parsed summary of `worldgen/noise_settings/*.json` for Rust terrain
/// generator porting.
#[derive(Debug, Clone, Deserialize)]
pub struct NoiseSettingsSpec {
    #[serde(default)]
    pub sea_level: i32,
    #[serde(default)]
    pub disable_mob_generation: bool,
    #[serde(default)]
    pub aquifers_enabled: bool,
    #[serde(default)]
    pub ore_veins_enabled: bool,
    #[serde(default)]
    pub noise: NoiseShapeSpec,
    #[serde(default)]
    pub surface_rule: Option<serde_json::Value>,
    #[serde(default)]
    pub noise_router: Option<serde_json::Value>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct NoiseShapeSpec {
    #[serde(default)]
    pub min_y: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub size_horizontal: u32,
    #[serde(default)]
    pub size_vertical: u32,
}

/// Parsed summary of `worldgen/biome/*.json` for climate/tint/feature loading.
#[derive(Debug, Clone, Deserialize)]
pub struct BiomeSpec {
    #[serde(default)]
    pub has_precipitation: bool,
    #[serde(default)]
    pub temperature: f32,
    #[serde(default)]
    pub downfall: f32,
    #[serde(default)]
    pub effects: BiomeEffectsSpec,
    #[serde(default)]
    pub features: Vec<Vec<serde_json::Value>>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct BiomeEffectsSpec {
    #[serde(default)]
    pub sky_color: u32,
    #[serde(default)]
    pub fog_color: u32,
    #[serde(default)]
    pub water_color: u32,
    #[serde(default)]
    pub water_fog_color: u32,
    #[serde(default)]
    pub grass_color: Option<u32>,
    #[serde(default)]
    pub foliage_color: Option<u32>,
}

/// Parsed summary of `dimension_type/*.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct DimensionTypeSpec {
    #[serde(default)]
    pub min_y: i32,
    #[serde(default)]
    pub height: i32,
    #[serde(default)]
    pub logical_height: i32,
    #[serde(default)]
    pub coordinate_scale: f64,
    #[serde(default)]
    pub has_skylight: bool,
    #[serde(default)]
    pub has_ceiling: bool,
}

/// Parsed summary of `worldgen/placed_feature/*.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct PlacedFeatureSpec {
    pub feature: serde_json::Value,
    #[serde(default)]
    pub placement: Vec<serde_json::Value>,
}

/// Parsed summary of `worldgen/configured_feature/*.json`.
#[derive(Debug, Clone, Deserialize)]
pub struct ConfiguredFeatureSpec {
    #[serde(rename = "type")]
    pub feature_type: String,
    #[serde(default)]
    pub config: serde_json::Value,
}
