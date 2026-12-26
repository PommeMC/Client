use std::borrow::Cow;
use std::collections::HashMap;
use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock, PoisonError, RwLock, RwLockReadGuard};

use pomme_block::BlockState;
use pomme_item::ItemStackData;
use pomme_item::components::{
    BannerPatterns, CustomModelData, DyeColor, DyedColor, FireworkExplosion, ItemModel,
    PotDecorations, PotionContents,
};
use pomme_registry::builtin::{ItemKind, MobEffect, Potion};
use pomme_registry::{Identifier, Registry};
use serde::{Deserialize, Serialize};

use super::item_model::{ItemContext, ItemModelTree, ResolvedItem};

const BLOCK_CACHE_FILE: &str = "block_cache_v4.json";

use super::block_state_table::BlockStateTable;
use super::json_bundle::JsonBundle;
use super::model::{BakedModel, WeightedModels};
use super::{BlockTags, model};
use crate::net::registry_holder::RegistryHolder;
use crate::world::block_entity::banner_pattern_assets;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Tint {
    None,
    Grass,
    /// Tall grass and large fern sample the lower block's biome for their upper
    /// half.
    DoubleGrass,
    Foliage,
    DryFoliage,
    Water,
    /// Fixed vanilla block tint color (`0xRRGGBB`).
    Constant(u32),
    /// Power-level color, resolved at mesh time from the state's `power`.
    Redstone,
    /// Age-dependent melon/pumpkin stem color.
    Stem,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct FaceTextures {
    pub top: String,
    pub bottom: String,
    pub north: String,
    pub south: String,
    pub east: String,
    pub west: String,
    pub side_overlay: Option<String>,
    pub tint: Tint,
    /// The model's `particle` texture slot (vanilla `getParticleMaterial`),
    /// used for block-break particles.
    #[serde(default)]
    pub particle: Option<String>,
}

impl FaceTextures {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        top: &str,
        bottom: &str,
        north: &str,
        south: &str,
        east: &str,
        west: &str,
        side_overlay: Option<&str>,
        tint: Tint,
    ) -> Self {
        Self {
            top: top.into(),
            bottom: bottom.into(),
            north: north.into(),
            south: south.into(),
            east: east.into(),
            west: west.into(),
            side_overlay: side_overlay.map(Into::into),
            tint,
            particle: None,
        }
    }

    pub fn uniform(name: &str, tint: Tint) -> Self {
        Self::new(name, name, name, name, name, name, None, tint)
    }
}

/// A block state's model lookups, resolved once per state.
struct StateRender {
    model: Option<Arc<WeightedModels>>,
    opaque_full_cube: bool,
    occludes: bool,
    hidden_when_enclosed: bool,
}

#[derive(Default)]
pub struct BlockRenderAssets {
    textures: HashMap<String, FaceTextures>,
    baked: model::BakedModelMap,
    /// Per block-state table slot, every state's resolved model lookups,
    /// indexed by state id; built on first use of the slot. The mesher queries
    /// these for every block and neighbour, so they must not hash or parse.
    state_render: [OnceLock<Box<[StateRender]>>; super::TABLE_SLOTS],
    item_models: HashMap<String, BakedModel>,
    flat_item_textures: std::collections::HashSet<String>,
    flat_item_texture_keys: HashMap<String, Vec<Option<String>>>,
    item_gui_transforms: HashMap<String, model::DisplayTransform>,
    item_ground_transforms: HashMap<String, glam::Mat4>,
    item_tint_sources: HashMap<String, Vec<model::ItemTintSource>>,
    item_trees: HashMap<String, ItemModelTree>,
    item_bundle_selections: std::collections::HashSet<String>,
    default_grass_color: u32,
    banner_textures: Vec<String>,
    /// The server's banner pattern `asset_id`s, by protocol id.
    banner_assets: RwLock<Vec<Identifier>>,
}

/// Lightweight view of CPU assets paired with the session's explicitly selected
/// state table.
#[derive(Clone, Copy)]
pub(crate) struct BlockRenderView<'a> {
    assets: &'a BlockRenderAssets,
    block_state_table: BlockStateTable,
}

/// Owned, lightweight view of CPU-asset and state-table snapshot for deferred
/// rendering work. Cloning shares the assets; queries borrow the existing
/// render view.
#[derive(Clone)]
pub(crate) struct OwnedBlockRenderView {
    assets: Arc<BlockRenderAssets>,
    block_state_table: BlockStateTable,
    /// The server's block tags, for the few the renderer reads.
    tags: Arc<BlockTags>,
}

impl OwnedBlockRenderView {
    pub(crate) fn block_state_table(&self) -> BlockStateTable {
        self.block_state_table
    }

    pub(crate) fn new(
        assets: Arc<BlockRenderAssets>,
        block_state_table: BlockStateTable,
        tags: Arc<BlockTags>,
    ) -> Self {
        Self {
            assets,
            block_state_table,
            tags,
        }
    }

    pub(crate) fn tags(&self) -> &Arc<BlockTags> {
        &self.tags
    }

    pub(crate) fn set_tags(&mut self, tags: Arc<BlockTags>) {
        self.tags = tags;
    }

    pub(crate) fn as_view(&self) -> BlockRenderView<'_> {
        self.assets.for_version(self.block_state_table)
    }
}

/// The stages of loading the block models and their atlas, each an equal
/// share of the progress.
#[derive(Clone, Copy)]
pub enum LoadStage {
    Files,
    Blockstates,
    Items,
    Textures,
}

impl LoadStage {
    const ALL: [Self; 4] = [Self::Files, Self::Blockstates, Self::Items, Self::Textures];
}

/// How far loading the block models and their atlas has got, for the splash.
#[derive(Default)]
pub struct LoadProgress {
    stage: AtomicU32,
    done: AtomicU32,
    total: AtomicU32,
}

impl LoadProgress {
    pub(crate) fn begin_stage(progress: Option<&Self>, stage: LoadStage, total: usize) {
        if let Some(progress) = progress {
            progress.done.store(0, Ordering::Relaxed);
            progress.total.store(total as u32, Ordering::Relaxed);
            progress.stage.store(stage as u32, Ordering::Relaxed);
        }
    }

    pub(crate) fn step(progress: Option<&Self>) {
        if let Some(progress) = progress {
            progress.done.fetch_add(1, Ordering::Relaxed);
        }
    }

    pub fn stage(&self) -> LoadStage {
        LoadStage::ALL[self.stage.load(Ordering::Relaxed) as usize]
    }

    pub fn fraction(&self) -> f32 {
        let total = self.total.load(Ordering::Relaxed).max(1);
        let done = self.done.load(Ordering::Relaxed).min(total);
        let stage = self.stage.load(Ordering::Relaxed);
        (stage as f32 + done as f32 / total as f32) / LoadStage::ALL.len() as f32
    }
}

/// The item definition `stack` draws with (vanilla
/// `ItemModelResolver.appendItemLayers`): its `item_model` component's id,
/// and none, so nothing drawn, when the component is removed.
/// The colour the `minecraft:banner` renderer of `stack`'s item definition
/// names.
pub fn banner_item_color(stack: &ItemStackData) -> Option<DyeColor> {
    DyeColor::from_name(item_definition(stack)?.strip_suffix("_banner")?)
}

pub fn item_definition(stack: &ItemStackData) -> Option<String> {
    stack
        .component::<ItemModel>()
        .map(|model| model.id.to_short_string())
}

impl BlockRenderAssets {
    pub fn load(
        inputs: &model::ModelInputs,
        cache_dir: Option<&Path>,
        use_vanilla_cache: bool,
        progress: Option<&LoadProgress>,
    ) -> Self {
        // Only vanilla textures are cached, so a cache shared between
        // profiles never carries one profile's resource packs into another.
        let cache_path = cache_dir
            .filter(|_| use_vanilla_cache)
            .map(|dir| dir.join(BLOCK_CACHE_FILE));

        // Parallel reads use selected contents even for custom packs. Never
        // read or write their data through the shared vanilla bundle cache.
        let bundle = JsonBundle::load(inputs, cache_dir.filter(|_| use_vanilla_cache), progress);

        let textures: Option<HashMap<String, FaceTextures>> =
            cache_path.as_deref().and_then(load_cache);
        if let Some(cached) = &textures {
            tracing::info!(
                "Block render assets: {} blocks (cached textures)",
                cached.len()
            );
        }

        let textures = textures.unwrap_or_else(|| {
            let mut textures = model::load_all_block_textures(inputs, &bundle);

            textures
                .entry("water".into())
                .or_insert_with(|| FaceTextures::uniform("water_still", Tint::None));
            textures
                .entry("lava".into())
                .or_insert_with(|| FaceTextures::uniform("lava_still", Tint::None));

            if let Some(path) = &cache_path {
                save_cache(path, &textures);
            }
            tracing::info!("Block render assets: {} blocks (built)", textures.len());
            textures
        });

        LoadProgress::begin_stage(progress, LoadStage::Blockstates, bundle.blockstates().len());
        let baked = model::bake_all_models(inputs, &bundle, progress);
        LoadProgress::begin_stage(progress, LoadStage::Items, bundle.item_names().len());
        let baked_items = model::bake_item_models(inputs, Some(&bundle), progress);
        let item_models = baked_items.models;
        let flat_item_textures = baked_items.generated_textures;
        let flat_item_texture_keys = baked_items.flat_texture_keys;
        let item_gui_transforms = baked_items.gui_transforms;
        let item_ground_transforms = baked_items.ground_transforms;
        let item_tint_sources = baked_items.tint_sources;
        let item_trees = baked_items.trees;
        let item_bundle_selections = baked_items.bundle_selections;
        let default_grass_color = baked_items.default_grass_color;

        Self {
            textures,
            baked,
            state_render: [const { OnceLock::new() }; super::TABLE_SLOTS],
            item_models,
            flat_item_textures,
            flat_item_texture_keys,
            item_gui_transforms,
            item_ground_transforms,
            item_tint_sources,
            item_trees,
            item_bundle_selections,
            default_grass_color,
            banner_textures: inputs.banner_textures.clone(),
            banner_assets: RwLock::new(banner_pattern_assets(&RegistryHolder::default())),
        }
    }

    pub(crate) fn for_version(&self, block_state_table: BlockStateTable) -> BlockRenderView<'_> {
        BlockRenderView {
            assets: self,
            block_state_table,
        }
    }

    pub fn get_item_model(&self, name: &str) -> Option<Cow<'_, BakedModel>> {
        if let Some(model) = self.item_models.get(name) {
            return Some(Cow::Borrowed(model));
        }
        let plain = self.item_models.get(model::item_mesh_base(name))?;
        model::item_mesh_variant(plain, name).map(Cow::Owned)
    }

    /// The mesh and display model `stack` draws with in `context`: its item
    /// definition's tree evaluated for it (vanilla
    /// `ItemModelResolver.appendItemLayers`), the missing model for a
    /// definition no pack has (`ModelManager.getItemModel`), and none when it
    /// draws nothing.
    pub fn set_banner_assets(&self, assets: Vec<Identifier>) {
        *self
            .banner_assets
            .write()
            .unwrap_or_else(PoisonError::into_inner) = assets;
    }

    pub fn banner_assets(&self) -> RwLockReadGuard<'_, Vec<Identifier>> {
        self.banner_assets
            .read()
            .unwrap_or_else(PoisonError::into_inner)
    }

    pub fn resolve_item(
        &self,
        stack: &ItemStackData,
        context: &ItemContext,
    ) -> Option<ResolvedItem> {
        let definition = item_definition(stack)?;
        let Some(tree) = self.item_trees.get(&definition) else {
            return Some(ResolvedItem::missing());
        };
        let mut resolved = tree.resolve(stack, context)?;
        // Every colour's banner draws the one banner mesh, in its layers.
        if resolved.special
            && let Some(base) = banner_item_color(stack)
        {
            let patterns = stack.component::<BannerPatterns>();
            let assets = self.banner_assets();
            resolved.model = model::banner_item_key(base, &patterns.unwrap_or_default(), &assets);
        }
        // A special renderer Pomme draws as its flat sprite is placed as one,
        // not by a `base` posed for the renderer's model.
        if resolved.special && !self.has_item_mesh(&resolved.model) {
            resolved.display = None;
        }
        if stack.kind == ItemKind::DecoratedPot
            && resolved.model == model::item_mesh_base(&resolved.model)
            && let Some(key) = stack
                .component::<PotDecorations>()
                .and_then(|decorations| model::pot_item_key(&decorations))
        {
            resolved.model = key;
        }
        Some(resolved)
    }

    /// The mesh `stack` draws with in `context`, if any.
    pub fn stack_model_key(&self, stack: &ItemStackData, context: &ItemContext) -> Option<String> {
        self.resolve_item(stack, context)
            .map(|resolved| resolved.model)
    }

    /// The mesh `stack` draws with in `context`. For no stack, the item
    /// `name`'s default stack, as vanilla icons draw one; a `name` naming no
    /// item is a mesh key already.
    pub fn model_key(
        &self,
        name: &str,
        stack: Option<&ItemStackData>,
        context: &ItemContext,
    ) -> Option<String> {
        match (stack, name.parse::<ItemKind>()) {
            (Some(stack), _) => self.stack_model_key(stack, context),
            (None, Ok(kind)) => self.stack_model_key(&ItemStackData::new(kind, 1), context),
            (None, Err(())) => Some(name.to_owned()),
        }
    }

    /// Whether `definition` composes a selected bundle's stack between its
    /// layers (`bundle/has_selected_item`).
    pub fn composes_bundle_selection(&self, definition: &str) -> bool {
        self.item_bundle_selections.contains(definition)
    }

    /// Whether `key` bakes a 3D model or a generated flat sprite.
    pub fn has_item_mesh(&self, key: &str) -> bool {
        self.item_models.contains_key(model::item_mesh_base(key))
            || self.flat_item_texture_keys.contains_key(key)
    }

    /// Every item with a baked 3D model or a generated flat sprite.
    pub fn item_names(&self) -> impl Iterator<Item = &str> + '_ {
        self.item_models
            .keys()
            .chain(self.flat_item_texture_keys.keys())
            .map(String::as_str)
    }

    pub fn flat_item_textures(&self) -> impl Iterator<Item = &str> + '_ {
        self.flat_item_textures.iter().map(String::as_str)
    }

    /// A flat item's layer textures indexed by layer (`None` = unresolvable),
    /// defaulting to the item's own sprite.
    pub fn flat_item_layers(&self, name: &str) -> Vec<Option<String>> {
        self.flat_item_texture_keys
            .get(name)
            .cloned()
            .unwrap_or_else(|| vec![Some(format!("item/{name}"))])
    }

    /// Evaluate the selected item model's tint-source list for this stack.
    /// Vanilla keeps the full list, and model-face `tintindex` values address
    /// it directly, so resource-pack entries must not be truncated or shifted.
    pub fn item_tint_palette(
        &self,
        name: &str,
        stack: Option<&ItemStackData>,
        team_color: Option<u32>,
    ) -> Vec<u32> {
        if let Some(palette) = model::banner_item_palette(name) {
            return palette;
        }
        self.item_tint_sources
            .get(name)
            .map(|sources| {
                sources
                    .iter()
                    .map(|source| evaluate_item_tint(source, stack, team_color))
                    .collect()
            })
            .unwrap_or_default()
    }

    pub(crate) fn get_item_gui_transform(&self, name: &str) -> model::DisplayTransform {
        self.item_gui_transforms
            .get(model::item_mesh_base(name))
            .copied()
            .unwrap_or(model::DisplayTransform::IDENTITY)
    }

    pub fn get_item_ground_transform(&self, name: &str) -> Option<glam::Mat4> {
        self.item_ground_transforms
            .get(model::item_mesh_base(name))
            .copied()
    }

    fn state_render(
        &self,
        block_state_table: BlockStateTable,
        state: BlockState,
    ) -> Option<&StateRender> {
        let slot = block_state_table.table_slot();
        self.state_render[slot]
            .get_or_init(|| {
                block_state_table
                    .table()
                    .iter()
                    .map(|block_state_data| {
                        let model = self
                            .resolve_model(block_state_data.id, &block_state_data.properties)
                            .cloned();
                        // TODO: the occlusion graph reads this for vanilla's
                        // `isSolidRender` (`canOcclude` and a full occlusion
                        // shape), but it still counts the model's quads and
                        // ignores `canOcclude`, so glass counts as solid there.
                        let first = model.as_deref().map(WeightedModels::first);
                        let opaque_full_cube =
                            !block_state_data.is_air && first.is_some_and(|m| m.is_full_cube);
                        let occludes = block_state_data.occludes_neighbor_faces();
                        let all_quads_cull =
                            first.is_some_and(|m| m.quads.iter().all(|q| q.cullface.is_some()));
                        StateRender {
                            model,
                            opaque_full_cube,
                            occludes,
                            hidden_when_enclosed: occludes
                                && all_quads_cull
                                && matches!(block_state_data.fluid.kind, super::FluidKind::Empty),
                        }
                    })
                    .collect()
            })
            .get(u32::from(state) as usize)
    }

    fn resolve_model(&self, block: &str, props: &super::PropMap) -> Option<&Arc<WeightedModels>> {
        let variants = &self.blockstate_layer(block, props)?.variants;

        if variants.len() == 1 {
            return variants.values().next();
        }

        // Vanilla variant keys only list the properties that affect the model,
        // so match by subset rather than exact string equality (an empty key
        // matches any state, serving as the default variant).
        variants
            .iter()
            .find(|(key, _)| {
                constraints_match(props, key.split(',').filter_map(|p| p.split_once('=')))
            })
            .map(|(_, model)| model)
            .or_else(|| variants.values().next())
    }

    fn blockstate_layer(
        &self,
        block: &str,
        props: &super::PropMap,
    ) -> Option<&model::BakedBlockstate> {
        let layers = self.baked.get(block)?;
        // Vanilla merges instantiated states, not JSON keys: a higher partial
        // variant definition leaves unmatched states in the lower layer.
        layers
            .iter()
            .rev()
            .find(|layer| {
                !layer.multipart.is_empty()
                    || layer.variants.keys().any(|key| {
                        constraints_match(props, key.split(',').filter_map(|p| p.split_once('=')))
                    })
            })
            .or_else(|| layers.first())
    }

    pub fn texture_names(&self) -> impl Iterator<Item = &str> + '_ {
        let face_textures = self.textures.values().flat_map(|ft| {
            let base = [
                &ft.top, &ft.bottom, &ft.north, &ft.south, &ft.east, &ft.west,
            ];
            base.into_iter()
                .map(|s| s.as_str())
                .chain(ft.side_overlay.as_deref())
        });

        let models = self
            .baked
            .values()
            .flatten()
            .flat_map(|layer| {
                layer
                    .variants
                    .values()
                    .flat_map(|models| models.models())
                    .chain(
                        layer
                            .multipart
                            .iter()
                            .flat_map(|entry| entry.models.models()),
                    )
            })
            .chain(self.item_models.values());
        let quad_textures =
            models.flat_map(|model| model.quads.iter().map(|quad| quad.texture.name()));
        let pot_patterns = model::POT_PATTERN_TEXTURES.iter().map(String::as_str);

        let banner_patterns = self.banner_textures.iter().map(String::as_str);

        face_textures
            .chain(quad_textures)
            .chain(pot_patterns)
            .chain(banner_patterns)
    }
}

impl<'a> BlockRenderView<'a> {
    pub(crate) fn block_state_table(self) -> BlockStateTable {
        self.block_state_table
    }

    pub(crate) fn get_textures(self, state: BlockState) -> Option<&'a FaceTextures> {
        self.assets
            .textures
            .get(self.block_state_table.block_state_data(state).id)
    }

    /// Whether the state's assets give it geometry to mesh.
    pub(crate) fn has_block_model(self, state: BlockState) -> bool {
        self.get_baked_model(state, ModelSeed::First).is_some()
            || self.get_multipart_quads(state, ModelSeed::First).is_some()
    }

    /// The state's variant model as `seed` picks it from a weighted list.
    pub(crate) fn get_baked_model(
        self,
        state: BlockState,
        seed: ModelSeed,
    ) -> Option<&'a BakedModel> {
        let models = self
            .assets
            .state_render(self.block_state_table, state)?
            .model
            .as_deref()?;
        Some(models.pick_with(|| seed.random()))
    }

    /// The state's model quads, its variant model's or its multipart cases'.
    pub(crate) fn model_quads(
        self,
        state: BlockState,
        seed: ModelSeed,
    ) -> Option<Vec<&'a model::BakedQuad>> {
        match self.get_baked_model(state, seed) {
            Some(model) => Some(model.quads.iter().collect()),
            None => self.get_multipart_quads(state, seed),
        }
    }

    /// `BlockStateModelWrapper.updateTints`: each of `quads`' tint layers as
    /// `BlockTintSource.color` gives it away from the world, by tint index.
    pub(crate) fn display_tints(self, state: BlockState, quads: &[&model::BakedQuad]) -> Vec<u32> {
        let data = self.block_state_table.block_state_data(state);
        let len = quads.iter().filter_map(|quad| quad.tint_index).max();
        let mut tints = vec![WHITE_TINT; len.map_or(0, |last| last as usize + 1)];
        for quad in quads {
            if let Some(index) = quad.tint_index {
                tints[index as usize] =
                    display_tint(data, quad.tint, self.assets.default_grass_color);
            }
        }
        tints
    }

    /// Vanilla `MultiPartModel.collectParts`: every matching case reseeded
    /// from one draw, so each picks as if alone. The draw waits for the first
    /// weighted case, as a single model's pick takes none.
    pub(crate) fn get_multipart_quads(
        self,
        state: BlockState,
        seed: ModelSeed,
    ) -> Option<Vec<&'a model::BakedQuad>> {
        let block_state_data = self.block_state_table.block_state_data(state);
        let entries = &self
            .assets
            .blockstate_layer(block_state_data.id, &block_state_data.properties)?
            .multipart;
        let mut draw = None;
        let mut quads = Vec::new();
        for entry in entries {
            if entry.when.matches(&block_state_data.properties) {
                let model = entry.models.pick_with(|| {
                    let draw =
                        *draw.get_or_insert_with(|| seed.random().map(|mut r| r.next_long()));
                    draw.map(crate::util::JavaRandom::new)
                });
                quads.extend(model.quads.iter());
            }
        }
        if quads.is_empty() { None } else { Some(quads) }
    }

    pub(crate) fn is_opaque_full_cube(self, state: BlockState) -> bool {
        self.assets
            .state_render(self.block_state_table, state)
            .is_some_and(|r| r.opaque_full_cube)
    }

    /// Full cubes that can occlude, excluding glass and other no-occlusion
    /// cubes.
    pub(crate) fn occludes_neighbor(self, state: BlockState) -> bool {
        self.assets
            .state_render(self.block_state_table, state)
            .is_some_and(|r| r.occludes)
    }

    /// Non-fluid occluders whose every quad has a cullface.
    pub(crate) fn hidden_when_enclosed(self, state: BlockState) -> bool {
        self.assets
            .state_render(self.block_state_table, state)
            .is_some_and(|r| r.hidden_when_enclosed)
    }
}

const WHITE_TINT: u32 = 0xFFFF_FFFF;

/// `BlockTintSource.color`: a tint layer's ARGB colour away from the world.
fn display_tint(data: &super::BlockStateData, tint: Tint, default_grass: u32) -> u32 {
    let opaque = |[r, g, b]: [f32; 3]| {
        u32::from_be_bytes([
            0xFF,
            (r * 255.0) as u8,
            (g * 255.0) as u8,
            (b * 255.0) as u8,
        ])
    };
    match (data.id(), tint) {
        // `BlockTintSources.sugarCane` and the lily pad's in-hand colour
        // differ from their world ones.
        ("sugar_cane", _) => WHITE_TINT,
        ("lily_pad", _) => 0xFF71_C35C,
        (_, Tint::None | Tint::Water) => WHITE_TINT,
        (_, Tint::Grass | Tint::DoubleGrass) => default_grass,
        (_, Tint::Foliage) => 0xFF48_B518,
        (_, Tint::DryFoliage) => 0xFF5C_3C32,
        (_, Tint::Constant(rgb)) => opaque_rgb(rgb),
        (_, Tint::Redstone) => opaque(data.redstone_wire_rgb()),
        (_, Tint::Stem) => opaque(data.stem_rgb()),
    }
}

/// Where a block model's weighted choices draw from.
#[derive(Clone, Copy)]
pub(crate) enum ModelSeed {
    /// The first choice, drawing nothing.
    First,
    /// A placed block's: `ModelBlockRenderer`'s random, seeded by
    /// `BlockState.getSeed`.
    // TODO: doors, double plants and beds override `getSeed` to share one
    // seed between their halves; no vanilla blockstate of theirs is weighted,
    // so only a resource pack's would differ.
    At([i32; 3]),
    /// A fixed seed: `BlockModelResolver.update`'s 42 for a block an entity
    /// draws.
    Fixed(i64),
}

impl ModelSeed {
    #[inline]
    fn random(self) -> Option<crate::util::JavaRandom> {
        match self {
            Self::First => None,
            Self::At([x, y, z]) => {
                Some(crate::util::JavaRandom::new(super::position_seed(x, y, z)))
            }
            Self::Fixed(seed) => Some(crate::util::JavaRandom::new(seed)),
        }
    }
}

fn opaque_rgb(color: u32) -> u32 {
    color | 0xFF00_0000
}

fn evaluate_item_tint(
    source: &model::ItemTintSource,
    stack: Option<&ItemStackData>,
    team_color: Option<u32>,
) -> u32 {
    match *source {
        model::ItemTintSource::Constant(color) | model::ItemTintSource::Grass { color } => color,
        // Vanilla preserves the configured default alpha for dye/firework, but
        // opacifies component colors.
        model::ItemTintSource::Dye { default } => stack
            .and_then(|stack| stack.component::<DyedColor>())
            .map(|color| opaque_rgb(color.rgb as u32))
            .unwrap_or(default),
        model::ItemTintSource::Firework { default } => stack
            .and_then(|stack| stack.component::<FireworkExplosion>())
            .and_then(|explosion| average_rgb(&explosion.colors))
            .unwrap_or(default),
        model::ItemTintSource::Potion { default } => stack
            .and_then(|stack| stack.component::<PotionContents>())
            .map(|contents| potion_contents_color(&contents, default))
            .unwrap_or_else(|| opaque_rgb(default)),
        model::ItemTintSource::CustomModelData { index, default } => stack
            .and_then(|stack| stack.component::<CustomModelData>())
            .and_then(|data| data.colors.get(index).copied())
            .map(|color| opaque_rgb(color as u32))
            .unwrap_or_else(|| opaque_rgb(default)),
        model::ItemTintSource::Team { default } => opaque_rgb(team_color.unwrap_or(default)),
    }
}

fn average_rgb(colors: &[i32]) -> Option<u32> {
    if colors.is_empty() {
        return None;
    }
    if colors.len() == 1 {
        return Some(opaque_rgb(colors[0] as u32));
    }
    let mut red = 0_u32;
    let mut green = 0_u32;
    let mut blue = 0_u32;
    for &color in colors {
        let color = color as u32;
        red += (color >> 16) & 0xFF;
        green += (color >> 8) & 0xFF;
        blue += color & 0xFF;
    }
    let count = colors.len() as u32;
    Some(opaque_rgb(
        ((red / count) << 16) | ((green / count) << 8) | (blue / count),
    ))
}

fn potion_contents_color(contents: &PotionContents, default: u32) -> u32 {
    if let Some(color) = contents.custom_color {
        return opaque_rgb(color as u32);
    }

    let mut effects: Vec<(u32, u32)> = Vec::new();
    if let Some(potion) = contents.potion {
        potion_effect_colors(potion, &mut effects);
    }
    for effect in &contents.custom_effects {
        if effect.details.show_particles {
            effects.push((
                mob_effect_color(effect.id),
                (effect.details.amplifier.max(0) as u32) + 1,
            ));
        }
    }
    opaque_rgb(weighted_effect_color(&effects).unwrap_or(default))
}

fn weighted_effect_color(effects: &[(u32, u32)]) -> Option<u32> {
    let mut red = 0_u64;
    let mut green = 0_u64;
    let mut blue = 0_u64;
    let mut weight_sum = 0_u64;
    for &(color, weight) in effects {
        let weight = weight as u64;
        red += ((color >> 16) & 0xFF) as u64 * weight;
        green += ((color >> 8) & 0xFF) as u64 * weight;
        blue += (color & 0xFF) as u64 * weight;
        weight_sum += weight;
    }
    let red = red.checked_div(weight_sum)? as u32;
    let green = green.checked_div(weight_sum)? as u32;
    let blue = blue.checked_div(weight_sum)? as u32;
    Some((red << 16) | (green << 8) | blue)
}

fn potion_effect_colors(potion: Potion, out: &mut Vec<(u32, u32)>) {
    use Potion::*;
    let one = |out: &mut Vec<(u32, u32)>, effect, amplifier: u32| {
        out.push((mob_effect_color(effect), amplifier + 1));
    };
    match potion {
        Water | Mundane | Thick | Awkward => {}
        NightVision | LongNightVision => one(out, MobEffect::NightVision, 0),
        Invisibility | LongInvisibility => one(out, MobEffect::Invisibility, 0),
        Leaping | LongLeaping => one(out, MobEffect::JumpBoost, 0),
        StrongLeaping => one(out, MobEffect::JumpBoost, 1),
        FireResistance | LongFireResistance => one(out, MobEffect::FireResistance, 0),
        Swiftness | LongSwiftness => one(out, MobEffect::Speed, 0),
        StrongSwiftness => one(out, MobEffect::Speed, 1),
        Slowness | LongSlowness => one(out, MobEffect::Slowness, 0),
        StrongSlowness => one(out, MobEffect::Slowness, 3),
        TurtleMaster | LongTurtleMaster => {
            one(out, MobEffect::Slowness, 3);
            one(out, MobEffect::Resistance, 2);
        }
        StrongTurtleMaster => {
            one(out, MobEffect::Slowness, 5);
            one(out, MobEffect::Resistance, 3);
        }
        WaterBreathing | LongWaterBreathing => one(out, MobEffect::WaterBreathing, 0),
        Healing => one(out, MobEffect::InstantHealth, 0),
        StrongHealing => one(out, MobEffect::InstantHealth, 1),
        Harming => one(out, MobEffect::InstantDamage, 0),
        StrongHarming => one(out, MobEffect::InstantDamage, 1),
        Poison | LongPoison => one(out, MobEffect::Poison, 0),
        StrongPoison => one(out, MobEffect::Poison, 1),
        Regeneration | LongRegeneration => one(out, MobEffect::Regeneration, 0),
        StrongRegeneration => one(out, MobEffect::Regeneration, 1),
        Strength | LongStrength => one(out, MobEffect::Strength, 0),
        StrongStrength => one(out, MobEffect::Strength, 1),
        Weakness | LongWeakness => one(out, MobEffect::Weakness, 0),
        Luck => one(out, MobEffect::Luck, 0),
        SlowFalling | LongSlowFalling => one(out, MobEffect::SlowFalling, 0),
        WindCharged => one(out, MobEffect::WindCharged, 0),
        Weaving => one(out, MobEffect::Weaving, 0),
        Oozing => one(out, MobEffect::Oozing, 0),
        Infested => one(out, MobEffect::Infested, 0),
    }
}

fn mob_effect_color(effect: MobEffect) -> u32 {
    crate::mob_effect::info(effect.to_u32()).map_or(0xFFFFFF, |info| info.color)
}

/// Whether every `key=value` constraint holds for `props`. A value may list
/// alternatives separated by `|`, as vanilla multipart `when` clauses do.
fn constraints_match<'a>(
    props: &super::PropMap,
    mut constraints: impl Iterator<Item = (&'a str, &'a str)>,
) -> bool {
    constraints.all(|(k, v)| {
        props
            .get(k)
            .is_some_and(|pv| v.split('|').any(|opt| opt == pv))
    })
}

pub(super) fn load_cache<T: serde::de::DeserializeOwned>(path: &Path) -> Option<T> {
    let data = std::fs::read(path).ok()?;
    serde_json::from_slice(&data).ok()
}

/// Atomic, since every client of a version shares the one cache.
pub(super) fn save_cache<T: Serialize>(path: &Path, value: &T) {
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    if let Ok(json) = serde_json::to_vec(value)
        && let Err(e) = crate::util::write_atomic(path, &json)
    {
        tracing::warn!("Failed to write {}: {e}", path.display());
    }
}

#[cfg(test)]
mod load_progress_tests {
    use super::{LoadProgress, LoadStage};

    #[test]
    fn each_stage_fills_an_equal_share() {
        let progress = LoadProgress::default();
        assert_eq!(progress.fraction(), 0.0);
        LoadProgress::begin_stage(Some(&progress), LoadStage::Blockstates, 4);
        LoadProgress::step(Some(&progress));
        assert_eq!(progress.fraction(), (1.0 + 0.25) / 4.0);
        // Steps past the total don't run into the next stage.
        for _ in 0..10 {
            LoadProgress::step(Some(&progress));
        }
        assert_eq!(progress.fraction(), 2.0 / 4.0);
        LoadProgress::begin_stage(Some(&progress), LoadStage::Items, 0);
        assert_eq!(progress.fraction(), 2.0 / 4.0);
        assert!(matches!(progress.stage(), LoadStage::Items));
    }
}

#[cfg(test)]
mod tint_tests {
    use pomme_item::ItemStack;
    use pomme_item::components::CustomModelData;
    use pomme_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn a_block_drawn_away_from_the_world_takes_its_in_hand_tints() {
        let table = BlockStateTable::native();
        let data = |name| table.block_state_data(table.find_state(name, &[]));
        let grass = 0xFF91_BD59;
        assert_eq!(display_tint(data("grass_block"), Tint::Grass, grass), grass);
        assert_eq!(
            display_tint(data("oak_leaves"), Tint::Foliage, grass),
            0xFF48_B518
        );
        // Grass-tinted in the world, white in hand.
        assert_eq!(
            display_tint(data("sugar_cane"), Tint::Grass, grass),
            WHITE_TINT
        );
        assert_eq!(
            display_tint(data("lily_pad"), Tint::Constant(0x20_8030), grass),
            0xFF71_C35C
        );
        assert_eq!(
            display_tint(data("pink_petals"), Tint::None, grass),
            WHITE_TINT
        );
    }

    /// A stack draws with the definition its `item_model` names, its item's
    /// own by default.
    #[test]
    fn a_stack_draws_with_its_item_model() {
        use pomme_item::components::ItemModel;
        let stick = ItemStackData::new(ItemKind::Stick, 1);
        assert_eq!(item_definition(&stick).as_deref(), Some("stick"));
        let ruby = stick.with(&ItemModel {
            id: pomme_registry::Identifier::new("pack:gems/ruby"),
        });
        assert_eq!(item_definition(&ruby).as_deref(), Some("pack:gems/ruby"));
        let diamond = ruby.with(&ItemModel {
            id: pomme_registry::Identifier::new("minecraft:diamond"),
        });
        assert_eq!(item_definition(&diamond).as_deref(), Some("diamond"));
        assert_eq!(item_definition(&diamond.without::<ItemModel>()), None);
    }

    /// A special Pomme draws as its flat sprite takes the default placement,
    /// while one it models keeps its `base`'s display.
    #[test]
    fn a_flat_special_drops_its_base_display() {
        use serde_json::json;

        use crate::world::block::item_model::DisplayContext;
        let special = |base| json!({"model": {"type": "special", "base": base, "model": {"type": "minecraft:shield"}}});
        let mut assets = BlockRenderAssets {
            textures: HashMap::new(),
            baked: HashMap::new(),
            state_render: std::array::from_fn(|_| OnceLock::new()),
            item_models: HashMap::new(),
            flat_item_textures: Default::default(),
            flat_item_texture_keys: HashMap::new(),
            item_gui_transforms: HashMap::new(),
            item_ground_transforms: HashMap::new(),
            item_tint_sources: HashMap::new(),
            item_trees: HashMap::new(),
            item_bundle_selections: Default::default(),
            default_grass_color: 0,
            banner_textures: Vec::new(),
            banner_assets: Default::default(),
        };
        for (name, base) in [
            ("trident", "item/trident_in_hand"),
            ("shield", "item/shield"),
        ] {
            let tree = ItemModelTree::parse(name, &special(base)).unwrap();
            assets.item_trees.insert(name.to_owned(), tree);
        }
        assets.item_models.insert(
            "shield".to_owned(),
            BakedModel {
                quads: Vec::new(),
                is_full_cube: false,
            },
        );
        let context = ItemContext::new(DisplayContext::FirstPersonRightHand, None);
        let display = |kind| {
            let stack = ItemStackData::new(kind, 1);
            assets.resolve_item(&stack, &context).unwrap().display
        };
        assert_eq!(display(ItemKind::Trident), None);
        assert_eq!(display(ItemKind::Shield).as_deref(), Some("item/shield"));
    }

    #[test]
    fn custom_model_data_tint_uses_requested_color_index_and_default() {
        let stack = ItemStack::from(ItemKind::Stone).with(&CustomModelData {
            floats: vec![],
            flags: vec![],
            strings: vec![],
            colors: vec![0x112233, 0x445566, 0x778899],
        });
        let stack = stack.as_present().unwrap();

        assert_eq!(
            evaluate_item_tint(
                &model::ItemTintSource::CustomModelData {
                    index: 1,
                    default: 0xABCDEF,
                },
                Some(stack),
                None,
            ),
            0xFF445566
        );
        assert_eq!(
            evaluate_item_tint(
                &model::ItemTintSource::CustomModelData {
                    index: 9,
                    default: 0xABCDEF,
                },
                Some(stack),
                None,
            ),
            0xFFABCDEF
        );
    }

    #[test]
    fn team_tint_uses_owner_team_color_or_default() {
        let source = model::ItemTintSource::Team { default: 0x123456 };
        assert_eq!(
            evaluate_item_tint(&source, None, Some(0xABCDEF)),
            0xFFABCDEF
        );
        assert_eq!(evaluate_item_tint(&source, None, None), 0xFF123456);
    }

    #[test]
    fn source_specific_alpha_matches_vanilla_fallback_rules() {
        let translucent = 0x80112233;
        assert_eq!(
            evaluate_item_tint(
                &model::ItemTintSource::Dye {
                    default: translucent
                },
                None,
                None,
            ),
            translucent
        );
        assert_eq!(
            evaluate_item_tint(
                &model::ItemTintSource::Firework {
                    default: translucent
                },
                None,
                None,
            ),
            translucent
        );
        for source in [
            model::ItemTintSource::Potion {
                default: translucent,
            },
            model::ItemTintSource::CustomModelData {
                index: 0,
                default: translucent,
            },
            model::ItemTintSource::Team {
                default: translucent,
            },
        ] {
            assert_eq!(evaluate_item_tint(&source, None, None), 0xFF112233);
        }
    }
}
