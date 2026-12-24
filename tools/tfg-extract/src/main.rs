//! TerraFirmaGreg-Modern Phase 1 asset & worldgen extractor.
//!
//! Reads mod `.jar` files directly (including nested `META-INF/jars/*.jar`),
//! layers `kubejs/` overrides on top, skips proprietary Mojang JARs, builds a
//! low-RAM `TFGP` binary index (`tfg-index.bin`), and writes a factual JSON
//! audit report.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::fs;
use std::io::{self, Cursor, Read, Seek};
use std::path::{Component, Path, PathBuf};

use regex::Regex;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tfg_data::{
    BLOCK_FLAG_HAS_BLOCKSTATE, BLOCK_FLAG_KUBEJS_OVERRIDE, BLOCK_FLAG_KUBEJS_STARTUP, BlockEntry,
    BlockStateJson, ITEM_FLAG_HAS_MODEL, ITEM_FLAG_KUBEJS_OVERRIDE, ITEM_FLAG_KUBEJS_STARTUP,
    InternedId, ItemEntry, MODEL_FLAG_GUI_LIGHT_FRONT, MODEL_FLAG_HAS_OVERRIDES,
    MODEL_FLAG_IS_BLOCK, MODEL_FLAG_KUBEJS_OVERRIDE, MemoryStats, ModelEntry, ModelJson,
    NoiseSettingsSpec, StringPoolBuilder, TEX_FLAG_ANIMATED, TEX_FLAG_KUBEJS_OVERRIDE,
    TextureEntry, TfgIndex, WG_FLAG_KUBEJS_OVERRIDE, WorldgenEntry, WorldgenKind, normalize_rl,
    parse_png_dimensions,
};
use zip::ZipArchive;

const SKIPPED_PROPRIETARY_JARS: &[&str] = &[
    "minecraft_server.jar",
    "server.jar",
    "client.jar",
    "minecraft.jar",
];

#[derive(Debug)]
struct Config {
    mods_dir: PathBuf,
    kubejs_dir: Option<PathBuf>,
    pakku_lock: Option<PathBuf>,
    out_dir: PathBuf,
    manifest_out: Option<PathBuf>,
    copy_assets: bool,
}

impl Config {
    fn parse() -> Result<Self, String> {
        let mut mods_dir = None;
        let mut kubejs_dir = None;
        let mut pakku_lock = None;
        let mut out_dir = PathBuf::from("tfg-extracted");
        let mut manifest_out = None;
        let mut copy_assets = true;

        let mut args = std::env::args().skip(1);
        while let Some(arg) = args.next() {
            match arg.as_str() {
                "--mods-dir" => mods_dir = args.next().map(PathBuf::from),
                "--kubejs-dir" => kubejs_dir = args.next().map(PathBuf::from),
                "--pakku-lock" => pakku_lock = args.next().map(PathBuf::from),
                "--out-dir" => {
                    out_dir = PathBuf::from(
                        args.next()
                            .ok_or_else(|| "missing --out-dir value".to_owned())?,
                    );
                }
                "--manifest-out" => manifest_out = args.next().map(PathBuf::from),
                "--no-copy" => copy_assets = false,
                "--help" | "-h" => {
                    return Err(
                        "Usage: tfg-extract --mods-dir <dir> [--kubejs-dir <dir>] [--pakku-lock <file>] [--out-dir <dir>] [--manifest-out <file>] [--no-copy]".to_owned()
                    );
                }
                other => return Err(format!("unknown argument: {other}")),
            }
        }

        Ok(Self {
            mods_dir: mods_dir.ok_or_else(|| "missing required --mods-dir".to_owned())?,
            kubejs_dir,
            pakku_lock,
            out_dir,
            manifest_out,
            copy_assets,
        })
    }
}

struct PendingTexture {
    source_mod: String,
    width: u16,
    height: u16,
    byte_size: u32,
    sha256_prefix: u64,
    animated: bool,
    kubejs_override: bool,
}

struct PendingBlock {
    source_mod: String,
    variant_count: u16,
    multipart_rules: u16,
    model_refs: Vec<String>,
    has_blockstate: bool,
    kubejs_startup: bool,
    kubejs_override: bool,
}

struct PendingItem {
    source_mod: String,
    model_id: Option<String>,
    kubejs_startup: bool,
    kubejs_override: bool,
}

struct PendingModel {
    source_mod: String,
    parent: Option<String>,
    tex_pairs: Vec<(String, String)>,
    element_count: u16,
    is_block: bool,
    gui_light_front: bool,
    has_overrides: bool,
    kubejs_override: bool,
}

struct PendingWorldgen {
    source_mod: String,
    kind: WorldgenKind,
    byte_size: u32,
    kubejs_override: bool,
}

#[derive(Default)]
struct State {
    jars_scanned: usize,
    nested_jars_scanned: usize,
    skipped_jars: Vec<String>,
    textures: BTreeMap<String, PendingTexture>,
    mcmeta_set: HashSet<String>,
    blocks: BTreeMap<String, PendingBlock>,
    items: BTreeMap<String, PendingItem>,
    models: BTreeMap<String, PendingModel>,
    worldgen: BTreeMap<(WorldgenKind, String), PendingWorldgen>,
    licenses: BTreeMap<String, usize>,
    mod_ids: BTreeSet<String>,
    parse_warnings: usize,
    bytes_copied: u64,
    files_copied: usize,
    dimension_samples: Vec<DimensionSummary>,
}

#[derive(Debug, Clone, Serialize)]
struct DimensionSummary {
    id: String,
    min_y: i32,
    height: i32,
    sea_level: i32,
}

#[derive(Debug, Serialize)]
struct PakkuSummary {
    minecraft_versions: Vec<String>,
    loaders: BTreeMap<String, String>,
    total_projects: usize,
    present_in_mods_dir: usize,
    missing_from_mods_dir: usize,
    missing_client_only_count: usize,
    missing_resource_packs_count: usize,
    missing_samples: Vec<String>,
}

#[derive(Debug, Serialize)]
struct Phase1Summary {
    modpack_version: String,
    minecraft_version: String,
    jars_scanned: usize,
    nested_jars_scanned: usize,
    skipped_proprietary_jars: Vec<String>,
    mod_ids_discovered: usize,
    totals: Totals,
    deduplication: DeduplicationStats,
    top_namespaces_by_assets: Vec<(String, NamespaceCounts)>,
    worldgen_by_kind: BTreeMap<String, usize>,
    noise_settings_samples: Vec<DimensionSummary>,
    license_breakdown: BTreeMap<String, usize>,
    unresolved_blockstate_models: usize,
    parse_warnings: usize,
    extracted_files_written: usize,
    extracted_bytes_written: u64,
    index_binary_bytes: usize,
    index_memory_stats: MemoryStats,
    pakku_lock: Option<PakkuSummary>,
}

#[derive(Debug, Default, Serialize)]
struct Totals {
    textures: usize,
    animated_textures: usize,
    blocks_total: usize,
    blocks_with_blockstate: usize,
    blocks_from_kubejs_startup: usize,
    items_total: usize,
    items_with_model: usize,
    items_from_kubejs_startup: usize,
    models_total: usize,
    models_block: usize,
    models_item: usize,
    worldgen_total: usize,
}

#[derive(Debug, Default, Serialize)]
struct DeduplicationStats {
    unique_texture_hashes: usize,
    duplicate_texture_entries: usize,
    estimated_duplicate_bytes_saved: u64,
    total_texture_file_bytes: u64,
}

#[derive(Debug, Default, Clone, Serialize)]
struct NamespaceCounts {
    textures: usize,
    blocks: usize,
    items: usize,
    models: usize,
    worldgen: usize,
}

impl NamespaceCounts {
    fn total(&self) -> usize {
        self.textures + self.blocks + self.items + self.models + self.worldgen
    }
}

fn sha256_prefix(bytes: &[u8]) -> u64 {
    let digest = Sha256::digest(bytes);
    u64::from_le_bytes([
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7],
    ])
}

fn is_safe_rel_path(rel: &str) -> bool {
    let p = Path::new(rel);
    !p.is_absolute()
        && p.components()
            .all(|c| matches!(c, Component::Normal(_) | Component::CurDir))
}

fn write_extracted_file(cfg: &Config, rel_path: &str, bytes: &[u8], state: &mut State) {
    if !cfg.copy_assets || !is_safe_rel_path(rel_path) {
        return;
    }
    let target = cfg.out_dir.join(rel_path);
    if let Some(parent) = target.parent()
        && fs::create_dir_all(parent).is_ok()
        && fs::write(&target, bytes).is_ok()
    {
        state.files_copied += 1;
        state.bytes_copied += bytes.len() as u64;
    }
}

fn split_asset_or_data(norm_path: &str) -> Option<(&str, &str, &str)> {
    let (root, rest) = norm_path.split_once('/')?;
    if root != "assets" && root != "data" {
        return None;
    }
    let (ns, rel) = rest.split_once('/')?;
    if ns.is_empty() || rel.is_empty() {
        return None;
    }
    Some((root, ns, rel))
}

fn ingest_entry(
    cfg: &Config,
    state: &mut State,
    norm_path: &str,
    bytes: &[u8],
    source_mod: &str,
    is_kubejs: bool,
) {
    let Some((root, ns, rel)) = split_asset_or_data(norm_path) else {
        if norm_path == "META-INF/mods.toml"
            && let Ok(text) = std::str::from_utf8(bytes)
        {
            parse_mods_toml(text, state);
        }
        return;
    };

    if root == "assets" {
        if let Some(tex_rel) = rel.strip_prefix("textures/") {
            if let Some(base) = tex_rel.strip_suffix(".png.mcmeta") {
                let id = format!("{ns}:{base}");
                state.mcmeta_set.insert(id.clone());
                if let Some(tex) = state.textures.get_mut(&id) {
                    tex.animated = true;
                }
                write_extracted_file(cfg, norm_path, bytes, state);
            } else if let Some(base) = tex_rel.strip_suffix(".png") {
                let id = format!("{ns}:{base}");
                let (width, height) = parse_png_dimensions(bytes).unwrap_or((0, 0));
                let animated = state.mcmeta_set.contains(&id);
                state.textures.insert(
                    id,
                    PendingTexture {
                        source_mod: source_mod.to_owned(),
                        width,
                        height,
                        byte_size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                        sha256_prefix: sha256_prefix(bytes),
                        animated,
                        kubejs_override: is_kubejs,
                    },
                );
                write_extracted_file(cfg, norm_path, bytes, state);
            }
        } else if let Some(bs_rel) = rel.strip_prefix("blockstates/") {
            if let Some(name) = bs_rel.strip_suffix(".json") {
                let id = format!("{ns}:{name}");
                match serde_json::from_slice::<BlockStateJson>(bytes) {
                    Ok(bs) => {
                        let model_refs = bs.referenced_models();
                        let variant_count = u16::try_from(bs.variants.len()).unwrap_or(u16::MAX);
                        let multipart_rules = u16::try_from(bs.multipart.len()).unwrap_or(u16::MAX);
                        let entry = state.blocks.entry(id).or_insert_with(|| PendingBlock {
                            source_mod: source_mod.to_owned(),
                            variant_count: 0,
                            multipart_rules: 0,
                            model_refs: Vec::new(),
                            has_blockstate: false,
                            kubejs_startup: false,
                            kubejs_override: false,
                        });
                        entry.source_mod = source_mod.to_owned();
                        entry.variant_count = variant_count;
                        entry.multipart_rules = multipart_rules;
                        entry.model_refs = model_refs;
                        entry.has_blockstate = true;
                        entry.kubejs_override |= is_kubejs;
                    }
                    Err(_) => state.parse_warnings += 1,
                }
                write_extracted_file(cfg, norm_path, bytes, state);
            }
        } else if let Some(model_rel) = rel.strip_prefix("models/")
            && let Some(model_name) = model_rel.strip_suffix(".json")
        {
            let id = format!("{ns}:{model_name}");
            let is_block = model_name.starts_with("block/");
            let is_item = model_name.starts_with("item/");
            match serde_json::from_slice::<ModelJson>(bytes) {
                Ok(model) => {
                    let tex_pairs = model.string_textures();
                    let gui_light_front = model.gui_light.as_deref() == Some("front");
                    let has_overrides = !model.overrides.is_empty();
                    let element_count = u16::try_from(model.elements.len()).unwrap_or(u16::MAX);
                    state.models.insert(
                        id.clone(),
                        PendingModel {
                            source_mod: source_mod.to_owned(),
                            parent: model.parent.map(|p| normalize_rl(&p)),
                            tex_pairs,
                            element_count,
                            is_block,
                            gui_light_front,
                            has_overrides,
                            kubejs_override: is_kubejs,
                        },
                    );
                    if is_item && let Some(item_name) = model_name.strip_prefix("item/") {
                        let item_id = format!("{ns}:{item_name}");
                        let item = state.items.entry(item_id).or_insert_with(|| PendingItem {
                            source_mod: source_mod.to_owned(),
                            model_id: None,
                            kubejs_startup: false,
                            kubejs_override: false,
                        });
                        item.source_mod = source_mod.to_owned();
                        item.model_id = Some(id);
                        item.kubejs_override |= is_kubejs;
                    }
                }
                Err(_) => state.parse_warnings += 1,
            }
            write_extracted_file(cfg, norm_path, bytes, state);
        }
    } else if root == "data"
        && let Some((kind, name)) = WorldgenKind::classify_data_path(rel)
    {
        let id = format!("{ns}:{name}");
        if kind == WorldgenKind::NoiseSettings
            && let Ok(spec) = serde_json::from_slice::<NoiseSettingsSpec>(bytes)
            && state.dimension_samples.len() < 40
        {
            state.dimension_samples.push(DimensionSummary {
                id: id.clone(),
                min_y: spec.noise.min_y,
                height: spec.noise.height,
                sea_level: spec.sea_level,
            });
        }
        state.worldgen.insert(
            (kind, id),
            PendingWorldgen {
                source_mod: source_mod.to_owned(),
                kind,
                byte_size: u32::try_from(bytes.len()).unwrap_or(u32::MAX),
                kubejs_override: is_kubejs,
            },
        );
        write_extracted_file(cfg, norm_path, bytes, state);
    }
}

fn parse_mods_toml(text: &str, state: &mut State) {
    for line in text.lines() {
        let trimmed = line.trim();
        if let Some(rest) = trimmed.strip_prefix("license")
            && let Some((_, rhs)) = rest.split_once('=')
        {
            let cleaned = rhs
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(['"', '\''])
                .to_owned();
            if !cleaned.is_empty() {
                *state
                    .licenses
                    .entry(normalize_license(&cleaned))
                    .or_insert(0) += 1;
            }
        } else if let Some(rest) = trimmed.strip_prefix("modId")
            && let Some((_, rhs)) = rest.split_once('=')
        {
            let cleaned = rhs
                .split('#')
                .next()
                .unwrap_or("")
                .trim()
                .trim_matches(['"', '\''])
                .to_owned();
            if !cleaned.is_empty() && !cleaned.starts_with('$') {
                state.mod_ids.insert(cleaned);
            }
        }
    }
}

fn normalize_license(raw: &str) -> String {
    let lower = raw.to_ascii_lowercase();
    if lower.contains("all rights reserved") || lower == "arr" {
        "All Rights Reserved".to_owned()
    } else if lower.contains("lgpl") {
        "LGPL".to_owned()
    } else if lower.contains("gpl") {
        "GPL".to_owned()
    } else if lower.contains("apache") {
        "Apache-2.0".to_owned()
    } else if lower.contains("mit") {
        "MIT".to_owned()
    } else if lower.contains("bsd") {
        "BSD".to_owned()
    } else if lower.contains("mpl") {
        "MPL".to_owned()
    } else if lower.contains("cc0") || lower.contains("creative commons") || lower.contains("cc-") {
        "CC".to_owned()
    } else {
        raw.chars().take(32).collect()
    }
}

fn scan_archive<R: Read + Seek>(
    cfg: &Config,
    state: &mut State,
    reader: R,
    source_label: &str,
    depth: u8,
) -> io::Result<()> {
    let Ok(mut archive) = ZipArchive::new(reader) else {
        state.parse_warnings += 1;
        return Ok(());
    };
    let mut nested_jars: Vec<(String, Vec<u8>)> = Vec::new();
    let mut buf = Vec::new();

    for i in 0..archive.len() {
        let Ok(mut file) = archive.by_index(i) else {
            continue;
        };
        if file.is_dir() {
            continue;
        }
        let Ok(raw_name) = file.name() else {
            continue;
        };
        let name = raw_name.replace('\\', "/");
        let interesting = name == "META-INF/mods.toml"
            || (depth < 2 && name.starts_with("META-INF/jars/") && name.ends_with(".jar"))
            || (name.starts_with("assets/")
                && (name.ends_with(".png")
                    || name.ends_with(".png.mcmeta")
                    || name.ends_with(".json")))
            || (name.starts_with("data/") && name.ends_with(".json"));
        if !interesting {
            continue;
        }
        buf.clear();
        if file.read_to_end(&mut buf).is_err() {
            state.parse_warnings += 1;
            continue;
        }
        if depth < 2 && name.starts_with("META-INF/jars/") && name.ends_with(".jar") {
            let nested_name = Path::new(&name)
                .file_name()
                .and_then(|s| s.to_str())
                .unwrap_or("nested.jar")
                .to_owned();
            nested_jars.push((nested_name, buf.clone()));
            continue;
        }
        ingest_entry(cfg, state, &name, &buf, source_label, false);
    }

    for (nested_name, jar_bytes) in nested_jars {
        state.nested_jars_scanned += 1;
        let label = format!("{source_label}!{nested_name}");
        let _ = scan_archive(cfg, state, Cursor::new(jar_bytes), &label, depth + 1);
    }
    Ok(())
}

fn walk_dir(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    paths.sort();
    for path in paths {
        if path.is_dir() {
            walk_dir(root, &path, out);
        } else if let Ok(rel) = path.strip_prefix(root) {
            let norm = rel.to_string_lossy().replace('\\', "/");
            out.push((norm, path));
        }
    }
}

fn scan_kubejs(cfg: &Config, kubejs_dir: &Path, state: &mut State) {
    let mut files = Vec::new();
    for sub in ["assets", "data"] {
        let dir = kubejs_dir.join(sub);
        if dir.is_dir() {
            walk_dir(kubejs_dir, &dir, &mut files);
        }
    }
    for (norm, path) in files {
        let interesting =
            norm.ends_with(".png") || norm.ends_with(".png.mcmeta") || norm.ends_with(".json");
        if !interesting {
            continue;
        }
        if let Ok(bytes) = fs::read(&path) {
            ingest_entry(cfg, state, &norm, &bytes, "kubejs", true);
        }
    }

    let startup_dir = kubejs_dir.join("startup_scripts");
    if startup_dir.is_dir() {
        scan_kubejs_startup(&startup_dir, state);
    }
}

fn scan_kubejs_startup(dir: &Path, state: &mut State) {
    let mut files = Vec::new();
    walk_dir(dir, dir, &mut files);
    let block_re = Regex::new(r#"StartupEvents\.registry\(\s*['"]block['"]"#).expect("valid regex");
    let item_re = Regex::new(r#"StartupEvents\.registry\(\s*['"]item['"]"#).expect("valid regex");
    let create_re =
        Regex::new(r#"event\.create\(\s*['"]([a-z0-9_.:/\-]+)['"]"#).expect("valid regex");

    for (_, path) in files {
        if path.extension().and_then(|s| s.to_str()) != Some("js") {
            continue;
        }
        let Ok(content) = fs::read_to_string(&path) else {
            continue;
        };
        let is_block_file = block_re.is_match(&content);
        let is_item_file = item_re.is_match(&content);
        if !is_block_file && !is_item_file {
            continue;
        }
        for cap in create_re.captures_iter(&content) {
            let raw_id = &cap[1];
            let full_id = if raw_id.contains(':') {
                raw_id.to_owned()
            } else {
                format!("kubejs:{raw_id}")
            };
            if is_block_file && !is_item_file {
                let entry = state.blocks.entry(full_id).or_insert_with(|| PendingBlock {
                    source_mod: "kubejs_startup".to_owned(),
                    variant_count: 0,
                    multipart_rules: 0,
                    model_refs: Vec::new(),
                    has_blockstate: false,
                    kubejs_startup: true,
                    kubejs_override: false,
                });
                entry.kubejs_startup = true;
            } else if is_item_file && !is_block_file {
                let entry = state.items.entry(full_id).or_insert_with(|| PendingItem {
                    source_mod: "kubejs_startup".to_owned(),
                    model_id: None,
                    kubejs_startup: true,
                    kubejs_override: false,
                });
                entry.kubejs_startup = true;
            }
        }
    }
}

fn summarize_pakku_lock(path: &Path, jar_names: &HashSet<String>) -> Option<PakkuSummary> {
    let text = fs::read_to_string(path).ok()?;
    let val: serde_json::Value = serde_json::from_str(&text).ok()?;
    let mc_versions = val
        .get("mc_versions")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|s| s.as_str().map(str::to_owned))
                .collect()
        })
        .unwrap_or_default();
    let loaders = val
        .get("loaders")
        .and_then(|v| v.as_object())
        .map(|obj| {
            obj.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_owned())))
                .collect()
        })
        .unwrap_or_default();

    let projects = val.get("projects").and_then(|v| v.as_array())?;
    let mut present = 0usize;
    let mut missing = 0usize;
    let mut missing_client = 0usize;
    let mut missing_rp = 0usize;
    let mut missing_samples = Vec::new();

    for proj in projects {
        let side = proj.get("side").and_then(|s| s.as_str()).unwrap_or("");
        let proj_type = proj.get("type").and_then(|s| s.as_str()).unwrap_or("");
        let file_name = proj
            .get("files")
            .and_then(|f| f.as_array())
            .and_then(|arr| arr.first())
            .and_then(|f| f.get("file_name"))
            .and_then(|s| s.as_str())
            .unwrap_or("");
        if jar_names.contains(file_name) {
            present += 1;
        } else {
            missing += 1;
            if side == "CLIENT" {
                missing_client += 1;
            }
            if proj_type == "RESOURCE_PACK" || file_name.ends_with(".zip") {
                missing_rp += 1;
            }
            if missing_samples.len() < 20 && !file_name.is_empty() {
                missing_samples.push(format!("{side}:{file_name}"));
            }
        }
    }

    Some(PakkuSummary {
        minecraft_versions: mc_versions,
        loaders,
        total_projects: projects.len(),
        present_in_mods_dir: present,
        missing_from_mods_dir: missing,
        missing_client_only_count: missing_client,
        missing_resource_packs_count: missing_rp,
        missing_samples,
    })
}

fn namespace_of(id: &str) -> String {
    id.split_once(':')
        .map_or("minecraft", |(ns, _)| ns)
        .to_owned()
}

fn build_index(state: &State, modpack_version: &str, mc_version: &str) -> (TfgIndex, usize) {
    let mut pool = StringPoolBuilder::new();
    let mut textures = Vec::with_capacity(state.textures.len());
    for (id, t) in &state.textures {
        let mut flags = 0u8;
        if t.animated {
            flags |= TEX_FLAG_ANIMATED;
        }
        if t.kubejs_override {
            flags |= TEX_FLAG_KUBEJS_OVERRIDE;
        }
        textures.push(TextureEntry {
            id: pool.intern(id),
            source_mod: pool.intern(&t.source_mod),
            width: t.width,
            height: t.height,
            byte_size: t.byte_size,
            sha256_prefix: t.sha256_prefix,
            flags,
        });
    }

    let mut block_model_refs = Vec::new();
    let mut blocks = Vec::with_capacity(state.blocks.len());
    let mut unresolved_blockstate_models = 0usize;
    for (id, b) in &state.blocks {
        let start = u32::try_from(block_model_refs.len()).unwrap_or(u32::MAX);
        for mref in &b.model_refs {
            if !state.models.contains_key(mref) {
                unresolved_blockstate_models += 1;
            }
            block_model_refs.push(pool.intern(mref));
        }
        let len = u16::try_from(b.model_refs.len()).unwrap_or(u16::MAX);
        let mut flags = 0u8;
        if b.has_blockstate {
            flags |= BLOCK_FLAG_HAS_BLOCKSTATE;
        }
        if b.kubejs_startup {
            flags |= BLOCK_FLAG_KUBEJS_STARTUP;
        }
        if b.kubejs_override {
            flags |= BLOCK_FLAG_KUBEJS_OVERRIDE;
        }
        blocks.push(BlockEntry {
            id: pool.intern(id),
            source_mod: pool.intern(&b.source_mod),
            variant_count: b.variant_count,
            multipart_rules: b.multipart_rules,
            model_refs_start: start,
            model_refs_len: len,
            flags,
        });
    }

    let mut items = Vec::with_capacity(state.items.len());
    for (id, it) in &state.items {
        let mut flags = 0u8;
        let model_id = match it.model_id.as_deref() {
            Some(m) => {
                flags |= ITEM_FLAG_HAS_MODEL;
                pool.intern(m)
            }
            None => InternedId::NONE,
        };
        if it.kubejs_startup {
            flags |= ITEM_FLAG_KUBEJS_STARTUP;
        }
        if it.kubejs_override {
            flags |= ITEM_FLAG_KUBEJS_OVERRIDE;
        }
        items.push(ItemEntry {
            id: pool.intern(id),
            source_mod: pool.intern(&it.source_mod),
            model_id,
            flags,
        });
    }

    let mut model_texture_refs = Vec::new();
    let mut models = Vec::with_capacity(state.models.len());
    for (id, m) in &state.models {
        let start = u32::try_from(model_texture_refs.len()).unwrap_or(u32::MAX);
        for (k, v) in &m.tex_pairs {
            model_texture_refs.push((pool.intern(k), pool.intern(v)));
        }
        let len = u16::try_from(m.tex_pairs.len()).unwrap_or(u16::MAX);
        let mut flags = 0u8;
        if m.is_block {
            flags |= MODEL_FLAG_IS_BLOCK;
        }
        if m.gui_light_front {
            flags |= MODEL_FLAG_GUI_LIGHT_FRONT;
        }
        if m.has_overrides {
            flags |= MODEL_FLAG_HAS_OVERRIDES;
        }
        if m.kubejs_override {
            flags |= MODEL_FLAG_KUBEJS_OVERRIDE;
        }
        models.push(ModelEntry {
            id: pool.intern(id),
            source_mod: pool.intern(&m.source_mod),
            parent: m
                .parent
                .as_deref()
                .map_or(InternedId::NONE, |p| pool.intern(p)),
            tex_pairs_start: start,
            tex_pairs_len: len,
            element_count: m.element_count,
            flags,
        });
    }

    let mut worldgen = Vec::with_capacity(state.worldgen.len());
    for ((_, id), wg) in &state.worldgen {
        let flags = if wg.kubejs_override {
            WG_FLAG_KUBEJS_OVERRIDE
        } else {
            0
        };
        worldgen.push(WorldgenEntry {
            id: pool.intern(id),
            source_mod: pool.intern(&wg.source_mod),
            kind: wg.kind,
            byte_size: wg.byte_size,
            flags,
        });
    }

    let index = TfgIndex {
        modpack_version: modpack_version.to_owned(),
        minecraft_version: mc_version.to_owned(),
        strings: pool.finish(),
        textures,
        blocks,
        block_model_refs,
        items,
        models,
        model_texture_refs,
        worldgen,
    };
    (index, unresolved_blockstate_models)
}

fn main() -> Result<(), String> {
    let cfg = Config::parse()?;
    let mut state = State::default();

    let mut jar_paths: Vec<PathBuf> = fs::read_dir(&cfg.mods_dir)
        .map_err(|e| format!("failed to read {}: {e}", cfg.mods_dir.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("jar"))
        .collect();
    jar_paths.sort();

    let mut jar_names = HashSet::new();
    for jar_path in &jar_paths {
        let fname = jar_path
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("unknown.jar");
        if SKIPPED_PROPRIETARY_JARS
            .iter()
            .any(|s| s.eq_ignore_ascii_case(fname))
        {
            state.skipped_jars.push(fname.to_owned());
            continue;
        }
        jar_names.insert(fname.to_owned());
        state.jars_scanned += 1;
        let file = fs::File::open(jar_path)
            .map_err(|e| format!("failed to open {}: {e}", jar_path.display()))?;
        let _ = scan_archive(&cfg, &mut state, file, fname, 0);
    }

    if let Some(kubejs_dir) = &cfg.kubejs_dir
        && kubejs_dir.is_dir()
    {
        scan_kubejs(&cfg, kubejs_dir, &mut state);
    }

    let pakku_summary = cfg
        .pakku_lock
        .as_deref()
        .and_then(|p| summarize_pakku_lock(p, &jar_names));

    let (index, unresolved_blockstate_models) = build_index(&state, "0.13.21", "1.20.1");
    let encoded = index.to_bytes();
    let index_path = cfg.out_dir.join("tfg-index.bin");
    fs::create_dir_all(&cfg.out_dir)
        .map_err(|e| format!("failed to create {}: {e}", cfg.out_dir.display()))?;
    fs::write(&index_path, &encoded)
        .map_err(|e| format!("failed to write {}: {e}", index_path.display()))?;

    let _verified = TfgIndex::from_bytes(&encoded)
        .map_err(|e| format!("failed to verify written index: {e}"))?;

    let mut ns_counts: BTreeMap<String, NamespaceCounts> = BTreeMap::new();
    let mut hash_seen: HashSet<u64> = HashSet::new();
    let mut dup_count = 0usize;
    let mut dup_bytes = 0u64;
    let mut total_tex_bytes = 0u64;
    let mut animated_textures = 0usize;
    for (id, t) in &state.textures {
        ns_counts.entry(namespace_of(id)).or_default().textures += 1;
        total_tex_bytes += u64::from(t.byte_size);
        if t.animated {
            animated_textures += 1;
        }
        if !hash_seen.insert(t.sha256_prefix) {
            dup_count += 1;
            dup_bytes += u64::from(t.byte_size);
        }
    }

    let mut blocks_with_bs = 0usize;
    let mut blocks_kjs = 0usize;
    for (id, b) in &state.blocks {
        ns_counts.entry(namespace_of(id)).or_default().blocks += 1;
        if b.has_blockstate {
            blocks_with_bs += 1;
        }
        if b.kubejs_startup {
            blocks_kjs += 1;
        }
    }

    let mut items_with_model = 0usize;
    let mut items_kjs = 0usize;
    for (id, it) in &state.items {
        ns_counts.entry(namespace_of(id)).or_default().items += 1;
        if it.model_id.is_some() {
            items_with_model += 1;
        }
        if it.kubejs_startup {
            items_kjs += 1;
        }
    }

    let mut models_block = 0usize;
    let mut models_item = 0usize;
    for (id, m) in &state.models {
        ns_counts.entry(namespace_of(id)).or_default().models += 1;
        if m.is_block {
            models_block += 1;
        } else {
            models_item += 1;
        }
    }

    let mut wg_by_kind: BTreeMap<String, usize> = BTreeMap::new();
    for (kind, id) in state.worldgen.keys() {
        ns_counts.entry(namespace_of(id)).or_default().worldgen += 1;
        *wg_by_kind.entry(kind.as_str().to_owned()).or_insert(0) += 1;
    }

    let mut top_ns: Vec<(String, NamespaceCounts)> = ns_counts.into_iter().collect();
    top_ns.sort_by_key(|a| std::cmp::Reverse(a.1.total()));
    top_ns.truncate(25);

    let summary = Phase1Summary {
        modpack_version: "0.13.21".to_owned(),
        minecraft_version: "1.20.1".to_owned(),
        jars_scanned: state.jars_scanned,
        nested_jars_scanned: state.nested_jars_scanned,
        skipped_proprietary_jars: state.skipped_jars,
        mod_ids_discovered: state.mod_ids.len(),
        totals: Totals {
            textures: state.textures.len(),
            animated_textures,
            blocks_total: state.blocks.len(),
            blocks_with_blockstate: blocks_with_bs,
            blocks_from_kubejs_startup: blocks_kjs,
            items_total: state.items.len(),
            items_with_model,
            items_from_kubejs_startup: items_kjs,
            models_total: state.models.len(),
            models_block,
            models_item,
            worldgen_total: state.worldgen.len(),
        },
        deduplication: DeduplicationStats {
            unique_texture_hashes: hash_seen.len(),
            duplicate_texture_entries: dup_count,
            estimated_duplicate_bytes_saved: dup_bytes,
            total_texture_file_bytes: total_tex_bytes,
        },
        top_namespaces_by_assets: top_ns,
        worldgen_by_kind: wg_by_kind,
        noise_settings_samples: state.dimension_samples,
        license_breakdown: state.licenses,
        unresolved_blockstate_models,
        parse_warnings: state.parse_warnings,
        extracted_files_written: state.files_copied,
        extracted_bytes_written: state.bytes_copied,
        index_binary_bytes: encoded.len(),
        index_memory_stats: index.memory_stats(),
        pakku_lock: pakku_summary,
    };

    let json = serde_json::to_string_pretty(&summary)
        .map_err(|e| format!("failed to serialize summary: {e}"))?;
    let report_path = cfg.out_dir.join("reports").join("phase1-summary.json");
    if let Some(parent) = report_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("failed to create report dir: {e}"))?;
    }
    fs::write(&report_path, &json)
        .map_err(|e| format!("failed to write {}: {e}", report_path.display()))?;

    if let Some(manifest_out) = &cfg.manifest_out {
        if let Some(parent) = manifest_out.parent() {
            fs::create_dir_all(parent)
                .map_err(|e| format!("failed to create manifest dir: {e}"))?;
        }
        fs::write(manifest_out, &json)
            .map_err(|e| format!("failed to write {}: {e}", manifest_out.display()))?;
    }

    println!("{json}");
    Ok(())
}
