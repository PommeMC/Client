use std::collections::{HashMap, HashSet};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use glam::{DVec3, FloatExt as _, Mat4, Vec3Swizzles as _, dvec3};
use pomme_item::components::EquipmentSlot;
use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::serverbound::{ContainerClick, GamePacket};
use pomme_registry::builtin::{BlockEntityKind, EntityKind, ItemKind};
use pomme_registry::tags::entities::DEFLECTS_PROJECTILES;
use uuid::Uuid;
use winit::window::CursorIcon;

use crate::app::core::{AppCore, PlayerInputState, credits_key_mask};
use crate::app::input::{Action, InputKey, InputState, KeyBindings};
use crate::app::level_load::LevelLoadTracker;
use crate::app::phases::{Gfx, beacon_beam, spawner};
use crate::app::{TICK_RATE, input};
use crate::audio::{CATEGORY_AMBIENT, CATEGORY_WEATHER, SoundRef};
use crate::benchmark::{
    BenchMode, Benchmark, BenchmarkResult, ChunkLoadBench, ChunkLoadResult, ChunkLoadStep,
    UploadHandle, UploadStatus, upload_result,
};
use crate::entity::components::{LookDirection, Position};
use crate::entity::dimensions::EntityDimensions;
use crate::entity::light::{entity_light, is_on_fire};
use crate::entity::minecart::is_minecart;
use crate::entity::{
    EntityStore, ItemEntityStore, LivingEntity, is_container_entity, is_living_mob, lerp_angle,
    living_entity_dimensions,
};
use crate::net::connection::ConnectionHandle;
use crate::player::interaction::{
    HANDS, HitResult, InteractionHand, InteractionState, send_use_swing,
};
use crate::player::inventory::held_stack;
use crate::player::menu_click::{BundleClick, CARTOGRAPHY_RESULT_SLOT, ContainerKind};
use crate::player::tab_list::TabList;
use crate::player::{LocalPlayer, is_spectator};
use crate::position::{BlockPos, ChunkPos};
use crate::renderer::block_entity_model::SkullKind;
use crate::renderer::chunk::block_lighter::{self, LightLevels, WorldLight};
use crate::renderer::chunk::buffer::section_bit;
use crate::renderer::chunk::mesh_columns::MeshColumns;
use crate::renderer::chunk::mesh_source::MeshSource;
use crate::renderer::chunk::mesher::{BiomeClimate, ChunkMeshData, MeshDispatcher};
use crate::renderer::chunk::occlusion_graph::{self, section_mask};
use crate::renderer::distant::gpu::View as DistantView;
use crate::renderer::entity_model::{lerp, triangle_wave};
use crate::renderer::pipelines::block_entity;
use crate::renderer::pipelines::block_entity::PotRender;
use crate::renderer::pipelines::custom_geometry::CustomQuad;
use crate::renderer::pipelines::entity_renderer::{
    EntityRenderInfo, FallFlyingPose, MAX_OVERLAYS, NO_OVERLAY, PackShadow, WHITE_TINT,
    armor_render_infos, dye_color_tint, jeb_sheep_tint, standing_eye_height, wool_color_tint,
};
use crate::renderer::pipelines::entity_shadow::{ShadowCaster, ShadowScene};
use crate::renderer::pipelines::lightmap::LightmapInfo;
use crate::renderer::pipelines::menu_overlay::{MenuElement, TooltipLine};
use crate::renderer::pipelines::post_effect::PostEffect;
use crate::renderer::pipelines::shaderpack::PackWorld;
use crate::renderer::pipelines::sign_text::{SignFace, SignRenderInfo};
use crate::renderer::{Renderer, SkyState};
use crate::resources::managers::ResourceManager;
use crate::ui::beacon::{BeaconScreenState, build_beacon};
use crate::ui::chat::{ChatState, ChatUiAction, TooltipContext};
use crate::ui::container::WidgetKeys;
use crate::ui::death::{self, DeathAction};
use crate::ui::debug_entries::{self, DebugColumns, DebugEntryInput};
use crate::ui::loom::{LoomState, PatternSource, build_loom};
use crate::ui::pause::{self, PauseAction, PauseScreen};
use crate::ui::{cartography_table, common, hud};
use crate::world::block::BedDirection;
use crate::world::block::block_registry::{BlockDefinitions, BlockRegistry};
use crate::world::block::item_model::{DisplayContext, ItemContext};
use crate::world::block::model::CardinalLightType;
use crate::world::block_entity::{
    BlockEntities, decorated_pot_patterns, decorated_pot_transformation,
};
use crate::world::block_entity_anim::BlockEntityAnimStore;
use crate::world::chunk::ChunkStore;
use crate::world::map_data::MapStore;
use crate::world::tick_rate::TickRateManager;

/// The F3 "Mesh gate" line: among in-frustum columns, the sections drawn and
/// those skipped as occluded (the per-section occlusion win). Kept as each
/// walk lands and as columns unload, so F3 doesn't walk every column per
/// frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshGate {
    pub visible: u32,
    pub hidden: u32,
}

impl MeshGate {
    /// An in-frustum column's share: its `mask` out of `sections`.
    fn column(mask: u32, sections: u32) -> Self {
        let visible = mask.count_ones();
        Self {
            visible,
            hidden: sections.saturating_sub(visible),
        }
    }

    fn add(&mut self, mask: u32, sections: u32) {
        let column = Self::column(mask, sections);
        self.visible += column.visible;
        self.hidden += column.hidden;
    }

    /// Takes back what [`Self::add`] counted for the same column.
    pub(crate) fn remove(&mut self, mask: u32, sections: u32) {
        let column = Self::column(mask, sections);
        self.visible -= column.visible;
        self.hidden -= column.hidden;
    }
}

/// Which screen a server-opened container renders as.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum ContainerScreen {
    CraftingTable,
    Furnace(crate::ui::furnace::FurnaceVariant),
    Chest { rows: u8 },
    ShulkerBox,
    Anvil,
    Enchantment,
    Hopper,
    Dispenser,
    BrewingStand,
    Crafter,
    Smithing,
    Stonecutter,
    CartographyTable,
    Loom,
    Merchant,
    Beacon,
}

impl ContainerScreen {
    /// The click-prediction menu kind backing this screen, without the
    /// synced data some slots read (see [`OpenContainer::click_kind`]).
    pub fn click_kind(self) -> ContainerKind<'static> {
        match self {
            Self::CraftingTable => ContainerKind::CraftingTable,
            Self::Furnace(_) => ContainerKind::Furnace,
            Self::Chest { rows } => ContainerKind::Chest { rows },
            Self::ShulkerBox => ContainerKind::ShulkerBox,
            Self::Anvil => ContainerKind::Anvil,
            Self::Enchantment => ContainerKind::Enchantment,
            Self::Hopper => ContainerKind::Hopper,
            Self::Dispenser => ContainerKind::Dispenser,
            Self::BrewingStand => ContainerKind::BrewingStand(None),
            Self::Crafter => ContainerKind::Crafter { disabled: 0 },
            Self::Smithing => ContainerKind::Smithing(None),
            Self::Stonecutter => ContainerKind::Stonecutter(None),
            Self::CartographyTable => ContainerKind::CartographyTable,
            Self::Loom => ContainerKind::Loom,
            Self::Merchant => ContainerKind::Merchant,
            Self::Beacon => ContainerKind::Beacon(None),
        }
    }
}

/// A server-opened container screen.
pub struct OpenContainer {
    pub id: i32,
    pub title: String,
    #[cfg(feature = "test-harness")]
    pub menu: pomme_registry::builtin::MenuKind,
    pub screen: ContainerScreen,
    /// Menu slots in container indices; `inv_slots()` are backed by the
    /// player inventory.
    pub slots: Vec<pomme_item::ItemStack>,
    /// The menu's data values (`ClientboundContainerSetData`), e.g. furnace
    /// lit/cook progress or the anvil repair cost. Vanilla data slots are
    /// shorts; the enchanting table uses all 10 (costs, seed, clues) with -1
    /// sentinels, so values are kept sign-extended.
    pub data: [i16; 10],
    /// The anvil rename field's state; Some only for the anvil screen.
    pub anvil: Option<crate::ui::anvil::AnvilState>,
    /// The book animation's state; Some only for the enchantment screen.
    pub enchant: Option<crate::ui::enchantment::EnchantState>,
    /// The cycling slot icons; Some only for the smithing screen.
    pub smithing: Option<crate::ui::smithing::SmithingState>,
    /// The scroll and the input's recipes; Some only for the stonecutter
    /// screen.
    pub stonecutter: Option<crate::ui::stonecutter::StonecutterState>,
    /// The offered patterns and scroll; Some only for the loom screen.
    pub loom: Option<LoomState>,
    /// The trades, scroll and selection; Some only for the merchant screen.
    pub merchant: Option<crate::ui::merchant::MerchantState>,
    /// The picked powers and button focus; Some only for the beacon screen.
    pub beacon: Option<BeaconScreenState>,
    /// This menu's latest server state id, echoed in container clicks.
    pub state_id: u32,
}

impl OpenContainer {
    /// The container slots backed by the player inventory; container slot `i`
    /// in them maps to player inventory slot `i - start + 9`.
    fn inv_slots(&self) -> std::ops::Range<usize> {
        let kind = self.screen.click_kind();
        kind.inv_start()..kind.inv_end()
    }

    /// The click-prediction menu, with the crafter's disabled slots read from
    /// the menu data and the brewing stand's rules from `recipes`.
    pub fn click_kind<'a>(&self, recipes: &'a crate::recipe::RecipeBookState) -> ContainerKind<'a> {
        match self.screen {
            ContainerScreen::Crafter => ContainerKind::Crafter {
                disabled: crate::ui::crafter::disabled_slots(&self.data),
            },
            ContainerScreen::BrewingStand => ContainerKind::BrewingStand(Some(recipes)),
            ContainerScreen::Smithing => ContainerKind::Smithing(Some(recipes)),
            ContainerScreen::Stonecutter => ContainerKind::Stonecutter(Some(recipes)),
            ContainerScreen::Beacon => ContainerKind::Beacon(Some(recipes)),
            screen => screen.click_kind(),
        }
    }
}

pub struct GameState {
    pub chunk_store: ChunkStore,
    /// The light thread (vanilla `LevelLightEngine`, run off the game
    /// thread); recreated with the chunk store on dimension changes, polled
    /// once per frame.
    pub light_engine: crate::world::light::LightWorker,
    /// Set by [`Self::update_light`] when chunk-load light marked columns
    /// dirty; consumed by the visibility refresh as its new-loads signal.
    pub pending_load_rescan: bool,
    pub entity_store: EntityStore,
    /// Last server position for every spawned entity, including entity kinds
    /// Pomme does not otherwise render. Used by packet-driven entity-bound
    /// sounds.
    pub entity_positions: HashMap<i32, Position>,
    /// The kind of every spawned entity, for vehicles outside the living
    /// store.
    pub entity_kinds: HashMap<i32, EntityKind>,
    /// Entity ids whose shared `DATA_SILENT` flag is currently true.
    pub silent_entities: HashSet<i32>,
    /// The local player's playing `ElytraOnPlayerSoundInstance`s.
    pub elytra_winds: Vec<crate::audio::elytra_wind::ElytraWind>,
    /// Each minecart's rumble, by entity id.
    pub minecart_sounds: HashMap<i32, crate::audio::minecart::MinecartSound>,
    /// The inside rumbles of the cart the local player rides.
    pub riding_minecart_sounds: Vec<crate::audio::minecart::RidingMinecartSound>,
    pub position_set: bool,
    /// Vanilla `ClientPacketListener.levelLoadTracker`: present from login or
    /// respawn until the level is ready and `player_loaded` has been sent.
    pub level_load: Option<LevelLoadTracker>,
    /// Vanilla `ClientPacketListener.clientLoaded`. While false, the local
    /// player doesn't tick and sends no movement.
    pub client_loaded: bool,
    pub player: LocalPlayer,
    /// Bubble index the pop sound last played for, so each pop fires once.
    pub last_bubble_pop_sound_played: i32,
    pub biome_climate: Arc<HashMap<u32, BiomeClimate>>,
    /// The biome registry's names by id, built when a shader pack needs them.
    pack_biome_names: Arc<[String]>,
    pub player_walk_pos: f32,
    pub player_walk_speed: f32,
    pub player_prev_walk_speed: f32,
    pub mesh_dispatcher: MeshDispatcher,
    /// Every chunk seen, kept to draw past the loaded ones.
    pub(crate) distant: crate::renderer::distant::worker::DistantTerrain,
    /// Columns with blocks changed since `distant` took them, taken again
    /// on the way out.
    pub edited_columns: HashSet<ChunkPos>,
    /// Whether the server is this process, which the pause menu labels.
    pub singleplayer: bool,
    pub paused: bool,
    pub dead: bool,
    pub death_screen_open: bool,
    /// Vanilla `WinScreen`, open after leaving the End.
    pub win_screen: Option<crate::ui::win_screen::WinScreen>,
    pub show_death_screen: bool,
    pub hardcore: bool,
    /// The login packet's `onlineMode`: the tab list shows player heads.
    pub online_mode: bool,
    pub death_message: String,
    pub death_screen_ticks: u32,
    pub death_confirm: bool,
    pub death_confirm_ticks: u32,
    pub respawn_sent: bool,
    pub inventory_open: bool,
    pub creative_inventory_open: bool,
    /// The creative screen opened and has yet to hear of the inventory:
    /// vanilla's `addSlotListener` in its `init`.
    creative_listener_added: bool,
    pub creative_state: crate::ui::creative_inventory::CreativeState,
    /// The inventory menu's (container 0) latest server state id, echoed in
    /// container clicks; an open container keeps its own.
    pub inventory_state_id: u32,
    /// Carried (cursor) stack for container screens, driven by the server.
    pub cursor_item: pomme_item::ItemStack,
    /// The server-opened container screen (crafting table), if any.
    pub open_container: Option<OpenContainer>,
    /// Which container menu was open last frame (0 = survival inventory), to
    /// detect the close transition and send a container-close packet.
    pub container_was_open: Option<i32>,
    /// Active survival click-drag (button + slots covered), if any.
    pub inv_drag: Option<(crate::player::click::QuickCraftKind, Vec<u16>)>,
    /// Last survival left click (slot, time) for double-click detection.
    pub inv_last_click: Option<(u16, Instant)>,
    pub screen_cursor: CursorIcon,
    /// The selected entry of a bundle in (menu id, slot). Vanilla keeps it on
    /// the stack but never sends it, so a server update of the slot drops it.
    pub bundle_selection: Option<(i32, u16, i32)>,
    /// The slot the container screen hovered last frame (menu id, slot, and
    /// whether it held a bundle), for vanilla `onStopHovering`.
    pub bundle_hovered: Option<(i32, u16, bool)>,
    /// `BundleMouseActions`' `ScrollWheelHandler` accumulators (x, y).
    pub bundle_scroll: (f32, f32),
    /// Server registries, for hashing predicted container clicks.
    pub registries: Arc<crate::net::registry_holder::RegistryHolder>,
    /// Session metadata and state bindings to the app-owned block definitions.
    pub(crate) block_registry: BlockRegistry,
    /// Per-session recipe book, recipe container, ghost placement, and item
    /// tags.
    pub recipe_book: crate::recipe::RecipeBookState,
    /// The painting variants `#minecraft:placeable` lists, by registry id.
    pub placeable_paintings: Vec<i32>,
    /// By the registry's ids.
    pub banner_pattern_tags: HashMap<String, Vec<usize>>,
    pub recipe_book_ui: crate::ui::recipe_book::RecipeBookUiState,
    pub chat: ChatState,
    pub server_dialog: Option<crate::ui::server_dialog::ServerDialogState>,
    pub pack_prompt: Option<crate::ui::pack_prompt::PackPrompt>,
    pub sign_editor: Option<crate::ui::sign_edit::SignEditState>,
    pub server_links: Vec<crate::ui::server_dialog::ServerLink>,
    pub dialog_registry: Arc<crate::ui::server_dialog::DialogRegistry>,
    /// The connection is in the configuration phase (the join, or a
    /// reconfiguration), where dialogs can't run commands.
    pub configuring: bool,
    /// UI actions that request vanilla STOP_SLEEPING on the next update pass.
    pub stop_sleeping_requested: bool,
    pub command_tree: Option<Arc<crate::net::commands::CommandTree>>,
    pub tab_list: TabList,
    pub server_enforces_secure_chat: bool,
    /// Locator bar waypoints tracked by the server.
    pub waypoints: crate::world::waypoints::WaypointMap,
    pub maps: MapStore,
    /// Vanilla `Hud.toolHighlightTimer` / `lastToolHighlight` (see
    /// `tick_tool_highlight`).
    pub tool_highlight_timer: u32,
    pub last_tool_highlight: pomme_item::ItemStack,
    pub action_bar: Option<(Vec<crate::ui::text::TextSpan>, u64)>,
    pub title: crate::ui::title::TitleState,
    pub scoreboard: crate::ui::hud::Scoreboard,
    pub boss_bars: crate::ui::boss_bar::BossBarState,
    pub toasts: crate::ui::toast::ToastState,
    pub subtitles: crate::ui::subtitles::SubtitleOverlayState,
    /// Client tick counter (vanilla `player.tickCount`).
    pub tick_count: u64,
    /// Vanilla `Hud.autosaveIndicatorValue` / `lastAutosaveIndicatorValue`;
    /// driven by in-flight screenshot writes (pomme saves no worlds).
    pub saving_indicator_value: f32,
    pub last_saving_indicator_value: f32,
    /// Tick of the last XP progress change; the XP bar outprioritizes the
    /// locator bar for 100 ticks after it (vanilla
    /// `experienceDisplayStartTick`; `i64::MIN` = untouched since (re)spawn,
    /// so the first change after joining never takes priority).
    pub xp_display_start_tick: i64,
    /// Vehicle we are the controlling (first) passenger of, from
    /// `SetPassengers` (vanilla `getControlledVehicle`).
    pub controlled_vehicle_id: Option<i32>,
    /// Vehicle we are any passenger of (vanilla `getVehicle`).
    pub riding_vehicle_id: Option<i32>,
    /// Every vehicle's passengers, in `SetPassengers` order.
    pub vehicle_passengers: HashMap<i32, Vec<i32>>,
    /// Each leashed entity's holder, from `set_entity_link` (vanilla
    /// `Leashable.LeashData.delayedLeashHolderId`); the holder may spawn
    /// after the link.
    pub leash_holders: HashMap<i32, i32>,
    /// The yaw the local player's vehicle turned it by this tick, eased in by
    /// the camera (vanilla's `yRotO` to `yRot`).
    pub rider_yaw_turn: f32,
    /// Smoothed vignette darkness (vanilla `Hud.vignetteBrightness`).
    pub vignette_brightness: f32,
    /// `Hud.scopeScale`: the spyglass overlay growing to size.
    pub scope_scale: f32,
    pub interaction: InteractionState,
    pub world_border: crate::world::border::WorldBorder,
    pub sky_state: crate::renderer::SkyState,
    pub show_debug: bool,
    pub show_chunk_borders: bool,
    /// F1 (vanilla `hideGui`): the HUD, chat, and overlays don't render.
    pub hide_gui: bool,
    /// A chord fired while F3 was held, so releasing F3 must not toggle the
    /// overlay (vanilla `usedDebugKeyAsModifier`).
    pub f3_chord_consumed: bool,
    /// An overlay input was released while another debug modifier remained
    /// held.
    pub debug_overlay_pending: bool,
    /// Set by F3+A; consumed by `update_game` to re-mesh every loaded chunk.
    pub pending_chunk_reload: bool,
    /// Game mode before the last change (vanilla `previousLocalPlayerMode`),
    /// the F3+N return target.
    pub previous_game_mode: Option<u8>,
    /// The entity a spectator views the world from (vanilla
    /// `Minecraft.cameraEntity`); `None` is the local player.
    pub camera_entity: Option<i32>,
    /// Vanilla `spectatedEntityPostEffect`: the camera entity's view effect.
    pub spectator_effect: Option<PostEffect>,
    /// Vanilla `spectatedEntityEffectActive`, flipped by its toggle key.
    pub spectator_effect_active: bool,
    /// Current dimension identifier (e.g. "minecraft:overworld"), for F3+C.
    pub dimension: String,
    /// Dimension-type `cardinal_light`, which picks the terrain shade table
    /// and the item entity light directions.
    pub cardinal_light: CardinalLightType,
    /// Dimension-type `ambient_light`: 0 in the overworld, 0.1 in the
    /// nether, 0.25 in the end.
    pub ambient_light: f32,
    /// The current dimension's `default_clock`, whose ticks are its day time.
    pub default_clock: Option<String>,
    pub fixed_time: Option<u64>,
    /// The level is superflat (`ClientLevelData.isFlat`).
    pub flat: bool,
    pub clocks: crate::world::clock::ClientClocks,
    /// The current dimension's environment attribute layers, and the
    /// attributes they resolve to each tick.
    pub environment: crate::world::environment::Environment,
    pub environment_probe: crate::world::environment::EnvironmentProbe,
    /// The biomes around the camera, as of the latest tick.
    pub biome_weights: crate::world::environment::BiomeWeights,
    /// `ClientLevel.skyFlashTime`, in ticks.
    pub sky_flash_time: i32,
    pub hide_lightning_flashes: bool,
    /// Vanilla `LightmapRenderStateExtractor.blockLightFlicker`.
    pub block_light_flicker: f32,
    /// Set by the test harness's `deterministic` step.
    pub deterministic: bool,
    /// Set by the test harness's `hold_packets` step: incoming packets wait,
    /// as behind a slow connection.
    pub hold_packets: bool,
    /// F3+F4 game-mode switcher overlay, while open.
    pub game_mode_switcher: Option<crate::ui::game_mode_switcher::GameModeSwitcherState>,
    /// Spectator hotbar menu (vanilla `SpectatorGui`). Not a GUI screen: the
    /// cursor stays grabbed and mouse look stays live while it is open.
    pub spectator: crate::ui::spectator_menu::SpectatorGuiState,
    /// Last frame's switcher presence, to re-apply the cursor grab on change.
    switcher_was_open: bool,
    pub last_sent_input: PlayerInputState,
    pub last_sent_pos: Position,
    pub last_sent_look_dir: LookDirection,
    pub last_sent_on_ground: bool,
    pub last_sent_horizontal_collision: bool,
    pub was_sprinting: bool,
    pub position_send_counter: u32,
    pub options_from_game: bool,
    /// The open options screen leaves to the game, not the pause menu:
    /// Debug Options, which replaces any screen it opens over.
    pub options_close_to_game: bool,
    pub last_render_distance: u32,
    pub last_chat_visibility: crate::ui::chat::ChatVisibilitySetting,
    pub last_chat_colors: bool,
    pub last_skin_options: crate::ui::menu::SkinOptions,
    /// Whether this connection has sent `ClientInformation` in the game
    /// phase: vanilla's `remoteClientInformation`, null until it has.
    client_information_sent: bool,
    pub server_render_distance: u32,
    pub server_simulation_distance: u32,
    pub tick_rate: TickRateManager,
    pub item_entity_store: ItemEntityStore,
    pub non_living_store: crate::entity::non_living::NonLivingStore,
    pub particle_store: crate::particle::ParticleStore,
    pub level_runtime: crate::world::level::LevelRuntime,
    pub block_entity_anim: BlockEntityAnimStore,
    pub benchmark: Option<Benchmark>,
    pub benchmark_result: Option<BenchmarkResult>,
    /// In-flight/finished upload of the FPS result, while its overlay is shown.
    pub benchmark_upload: Option<UploadHandle>,
    /// Which pause screen is showing (main / benchmark submenu / chunk loader).
    pub pause_screen: PauseScreen,
    pub chunk_load_bench: Option<ChunkLoadBench>,
    pub chunk_load_result: Option<ChunkLoadResult>,
    /// Set by Esc while a chunk-load benchmark runs; consumed next frame to
    /// cancel it.
    pub chunk_load_abort: bool,
    /// In-flight/finished upload of the chunk-load result, while its overlay is
    /// shown.
    pub chunk_load_upload: Option<UploadHandle>,
    /// Last frame's `update_game` CPU phase timings, for the chunk-load
    /// benchmark's worst-frame breakdown.
    pub last_update_phases: crate::benchmark::UpdatePhases,
    /// Which loaded columns need (re)meshing.
    mesh_columns: MeshColumns,
    /// Meshes that didn't fit the frame's staging buffer, sent first next
    /// frame.
    pending_upload: Vec<ChunkMeshData>,
    /// The last walk's in-frustum columns and their visible-section masks, so
    /// an unloading column can leave `mesh_gate`.
    pub in_view_masks: HashMap<ChunkPos, u32>,
    /// The occlusion walk thread, holding every section's cave-cull
    /// visibility (vanilla `VisibilitySet`) as mesh results report it.
    pub walker: occlusion_graph::Walker,
    /// Per-column bitmask of sections whose mesh is finished and, if it had
    /// any geometry, uploaded — vanilla's "not `UNCOMPILED`", where an empty
    /// mesh counts too. The level load gate waits on the camera's bit.
    pub compiled: HashMap<ChunkPos, u32>,
    /// Highest upload epoch each section's visibility was sent from; mirrors
    /// the buffer's per-section geometry gate so a stale bulk can't re-stale
    /// an edited section's visibility.
    pub section_vis_epoch: HashMap<(ChunkPos, i32), u64>,
    pub mesh_gate: MeshGate,
    pub vis_valid: bool,
    /// Camera 8-block bucket that last triggered an occlusion walk — movement,
    /// not rotation, drives recomputes (vanilla's cadence).
    pub last_vis_cam: (i32, i32, i32),
    /// Whether a walk is in flight; its result is applied a few frames later.
    pub vis_walk_pending: bool,
    /// Bumped when the level is cleared, so an older walk's result is dropped.
    pub vis_generation: u64,
    /// Runtime toggle for graph-driven chunk occlusion culling (F3+O). When
    /// off, only frustum culling applies (full masks pushed to the
    /// renderer).
    pub chunk_occlusion_enabled: bool,
}

impl Drop for GameState {
    /// The edited columns stay as distant terrain, written to disk as
    /// `distant` drops.
    fn drop(&mut self) {
        self.keep_edited_columns();
    }
}

impl GameState {
    /// The day time is the dimension's default clock, unless it is fixed.
    pub fn sync_day_time(&mut self) {
        self.sky_state.day_time = self
            .fixed_time
            .unwrap_or_else(|| self.clocks.total_ticks(self.default_clock.as_deref()));
    }

    /// The mob a spectator views the world from, if it's one the client knows.
    pub fn spectated(&self) -> Option<&crate::entity::LivingEntity> {
        self.entity_store.living.get(&self.camera_entity?)
    }

    /// Vanilla `Minecraft.setCameraEntity`; `None` is the local player.
    pub fn set_camera(&mut self, id: Option<i32>) {
        self.camera_entity = id;
        self.check_spectator_effect(self.spectated().map(|e| e.entity_type));
    }

    /// Vanilla `GameRenderer.checkEntityPostEffect`: the effect of viewing
    /// the world as `camera`, `None` for no entity.
    pub fn check_spectator_effect(&mut self, camera: Option<EntityKind>) {
        self.spectator_effect = match camera {
            Some(EntityKind::Creeper) => Some(PostEffect::Creeper),
            Some(EntityKind::Spider | EntityKind::CaveSpider) => Some(PostEffect::Spider),
            Some(EntityKind::Enderman) => Some(PostEffect::Invert),
            _ => None,
        };
        self.spectator_effect_active = self.spectator_effect.is_some();
    }

    /// The spectator effect the frame draws: vanilla requests it only while
    /// it's toggled on.
    pub fn drawn_spectator_effect(&self) -> Option<PostEffect> {
        self.spectator_effect
            .filter(|_| self.spectator_effect_active)
    }

    /// This dimension's `skyDarken` as of the latest tick.
    pub fn sky_darken(&self) -> u8 {
        self.environment_probe.current().sky_darken()
    }

    /// The environment attributes at the current clock, biomes and weather.
    pub fn resolve_environment(&self) -> crate::world::environment::EnvAttributes {
        let sky = &self.sky_state;
        self.environment.resolve(
            sky.day_time as i64,
            &self.biome_weights,
            sky.rain(),
            sky.thunder(),
            self.sky_flashing(),
        )
    }

    /// `ClientLevel.getSkyFlashTime() > 0`.
    pub fn sky_flashing(&self) -> bool {
        self.sky_flash_time > 0 && !self.hide_lightning_flashes
    }

    /// Vanilla `EnvironmentAttributeProbe.tick`'s biome sampling around the
    /// camera, in quart cells.
    fn sample_biomes(&mut self, camera: glam::DVec3) {
        let plains = self.environment.plains;
        let chunks = &self.chunk_store;
        self.biome_weights =
            crate::world::environment::BiomeWeights::sample(camera * 0.25, |x, y, z| {
                chunks.noise_biome(x, y, z).unwrap_or(plains)
            });
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        mesh_source: &impl MeshSource,
        resources: &dyn ResourceManager,
        render_distance: u32,
        singleplayer: bool,
        chat_options: crate::ui::chat::ChatOptions,
        skin_options: crate::ui::menu::SkinOptions,
        block_definitions: Rc<BlockDefinitions>,
        protocol: i32,
        distant_cache: Option<std::path::PathBuf>,
    ) -> Self {
        let block_registry = BlockRegistry::new(
            block_definitions,
            mesh_source.shared_render_assets(),
            protocol,
        );
        let biome_climate = Arc::new(HashMap::new());
        // The dimension's shade table arrives with `DimensionInfo`, which
        // builds a fresh dispatcher.
        let mesh_dispatcher = mesh_source.create_mesh_dispatcher(
            block_registry.owned_render_view(),
            biome_climate,
            resources,
            Default::default(),
        );

        let chunk_store = ChunkStore::new(render_distance);
        let distant = crate::renderer::distant::worker::DistantTerrain::new(
            mesh_dispatcher.distant_colors(),
            distant_cache,
        );
        Self {
            light_engine: crate::world::light::LightWorker::spawn(
                chunk_store.height(),
                chunk_store.min_y(),
                true,
                block_registry.block_state_table(),
            ),
            pending_load_rescan: false,
            chunk_store,
            entity_store: EntityStore::new(),
            entity_positions: HashMap::new(),
            entity_kinds: HashMap::new(),
            silent_entities: HashSet::new(),
            elytra_winds: Vec::new(),
            minecart_sounds: HashMap::new(),
            riding_minecart_sounds: Vec::new(),
            position_set: false,
            level_load: None,
            client_loaded: false,
            options_from_game: false,
            options_close_to_game: false,
            last_render_distance: render_distance,
            last_chat_visibility: chat_options.visibility,
            last_chat_colors: chat_options.colors,
            last_skin_options: skin_options,
            client_information_sent: false,
            server_render_distance: 0,
            server_simulation_distance: 0,
            tick_rate: TickRateManager::default(),
            item_entity_store: ItemEntityStore::new(),
            non_living_store: crate::entity::non_living::NonLivingStore::new(),
            particle_store: {
                let (grass, foliage, dry_foliage) = mesh_dispatcher.colormaps();
                crate::particle::ParticleStore::new(
                    mesh_source.uv_map().clone(),
                    grass,
                    foliage,
                    dry_foliage,
                )
            },
            block_entity_anim: BlockEntityAnimStore::default(),
            level_runtime: crate::world::level::LevelRuntime::new(),
            player: LocalPlayer::new(),
            last_bubble_pop_sound_played: 0,
            biome_climate: Arc::new(HashMap::new()),
            pack_biome_names: Arc::default(),
            player_walk_pos: 0.0,
            player_walk_speed: 0.0,
            player_prev_walk_speed: 0.0,
            mesh_dispatcher,
            distant,
            edited_columns: HashSet::new(),
            singleplayer,
            paused: false,
            dead: false,
            death_screen_open: false,
            win_screen: None,
            show_death_screen: true,
            hardcore: false,
            online_mode: false,
            death_message: String::new(),
            death_screen_ticks: 0,
            death_confirm: false,
            death_confirm_ticks: 0,
            respawn_sent: false,
            inventory_open: false,
            creative_inventory_open: false,
            creative_listener_added: false,
            creative_state: crate::ui::creative_inventory::CreativeState::new(),
            inventory_state_id: 0,
            cursor_item: pomme_item::ItemStack::Empty,
            open_container: None,
            container_was_open: None,
            inv_drag: None,
            inv_last_click: None,
            screen_cursor: CursorIcon::Default,
            bundle_selection: None,
            bundle_hovered: None,
            bundle_scroll: (0.0, 0.0),
            registries: Arc::new(crate::net::registry_holder::RegistryHolder::default()),
            block_registry,
            recipe_book: crate::recipe::RecipeBookState::default(),
            placeable_paintings: Vec::new(),
            banner_pattern_tags: HashMap::new(),
            recipe_book_ui: crate::ui::recipe_book::RecipeBookUiState::new(),
            chat: {
                let mut chat = ChatState::new();
                chat.set_options(chat_options);
                chat
            },
            server_dialog: None,
            pack_prompt: None,
            sign_editor: None,
            server_links: Vec::new(),
            dialog_registry: Arc::default(),
            configuring: true,
            stop_sleeping_requested: false,
            command_tree: None,
            tab_list: TabList::new(),
            server_enforces_secure_chat: false,
            waypoints: crate::world::waypoints::WaypointMap::default(),
            maps: MapStore::default(),
            tool_highlight_timer: 0,
            last_tool_highlight: pomme_item::ItemStack::Empty,
            action_bar: None,
            title: crate::ui::title::TitleState::default(),
            scoreboard: crate::ui::hud::Scoreboard::default(),
            boss_bars: crate::ui::boss_bar::BossBarState::default(),
            toasts: crate::ui::toast::ToastState::default(),
            subtitles: crate::ui::subtitles::SubtitleOverlayState::default(),
            tick_count: 0,
            saving_indicator_value: 0.0,
            last_saving_indicator_value: 0.0,
            xp_display_start_tick: i64::MIN,
            controlled_vehicle_id: None,
            riding_vehicle_id: None,
            vehicle_passengers: HashMap::new(),
            leash_holders: HashMap::new(),
            rider_yaw_turn: 0.0,
            vignette_brightness: 1.0,
            scope_scale: hud::SCOPE_SCALE_START,
            interaction: InteractionState::new(),
            world_border: crate::world::border::WorldBorder::default(),
            sky_state: SkyState::default_day(),
            show_debug: false,
            show_chunk_borders: false,
            hide_gui: false,
            f3_chord_consumed: false,
            debug_overlay_pending: false,
            pending_chunk_reload: false,
            previous_game_mode: None,
            camera_entity: None,
            spectator_effect: None,
            spectator_effect_active: false,
            dimension: String::new(),
            cardinal_light: Default::default(),
            ambient_light: 0.0,
            default_clock: None,
            fixed_time: None,
            flat: false,
            clocks: Default::default(),
            environment: Default::default(),
            environment_probe: Default::default(),
            biome_weights: Default::default(),
            sky_flash_time: 0,
            hide_lightning_flashes: false,
            block_light_flicker: 0.0,
            deterministic: false,
            hold_packets: false,
            game_mode_switcher: None,
            spectator: Default::default(),
            switcher_was_open: false,
            last_sent_input: PlayerInputState::default(),
            last_sent_pos: Position::default(),
            last_sent_look_dir: LookDirection::default(),
            last_sent_on_ground: false,
            last_sent_horizontal_collision: false,
            was_sprinting: false,
            position_send_counter: 0,
            benchmark: None,
            benchmark_result: None,
            benchmark_upload: None,
            pause_screen: PauseScreen::Main,
            chunk_load_bench: None,
            chunk_load_result: None,
            chunk_load_abort: false,
            chunk_load_upload: None,
            last_update_phases: crate::benchmark::UpdatePhases::default(),
            mesh_columns: MeshColumns::default(),
            pending_upload: Vec::new(),
            in_view_masks: HashMap::new(),
            walker: occlusion_graph::Walker::spawn(),
            compiled: HashMap::new(),
            section_vis_epoch: HashMap::new(),
            mesh_gate: MeshGate::default(),
            vis_valid: false,
            last_vis_cam: (i32::MIN, i32::MIN, i32::MIN),
            vis_walk_pending: false,
            vis_generation: 0,
            chunk_occlusion_enabled: true,
        }
    }

    /// Vanilla `LocalPlayer.jumpableVehicle() != null`: controlling a saddled
    /// equine. Equine `getJumpCooldown()` is always 0; camels/nautilus (dash
    /// cooldown) aren't tracked by the entity store yet.
    pub fn riding_jumpable_vehicle(&self) -> bool {
        self.controlled_vehicle_id
            .and_then(|id| self.entity_store.living.get(&id))
            .is_some_and(|e| {
                crate::entity::is_equine(&e.entity_type)
                    && e.equipment(EquipmentSlot::Saddle).is_some()
            })
    }

    /// The ridden vehicle when it is living; the living-store lookup is
    /// vanilla's `instanceof LivingEntity` gate.
    fn riding_vehicle(&self) -> Option<&crate::entity::LivingEntity> {
        self.riding_vehicle_id
            .and_then(|id| self.entity_store.living.get(&id))
    }

    /// The boat this client moves (`isLocalInstanceAuthoritative`): the one
    /// the player is the first passenger of.
    // TODO: other vehicles a player steers are its client's to move too;
    // Pomme leaves them to the server.
    pub fn steered_boat(&self) -> Option<i32> {
        self.controlled_vehicle_id.filter(|id| {
            self.entity_store
                .living
                .get(id)
                .is_some_and(|v| crate::entity::is_boat(v.entity_type))
        })
    }

    /// Vanilla `Hud.getPlayerVehicleWithHealth`: (health, max health) of the
    /// ridden vehicle when it is living (`Entity.showVehicleHealth`); boats
    /// share Pomme's living store but aren't living.
    pub fn vehicle_health(&self) -> Option<(f32, f32)> {
        self.riding_vehicle()
            .filter(|e| !crate::entity::is_boat(e.entity_type))
            .map(|e| (e.health, e.max_health))
    }

    /// Where passenger `id` (a `kind`) of `vehicle_id` rides: its feet, for
    /// a rider facing `rider_yaw`, and how a boat turns it.
    // TODO: the vehicles whose `positionRider` adds more (horses rearing,
    // camels, striders, `Minecart.positionRider`'s `rotateWithMinecart` turn).
    fn seat(&self, vehicle_id: i32, id: i32, kind: EntityKind, rider_yaw: f32) -> Option<Seat> {
        let passengers = self.vehicle_passengers.get(&vehicle_id)?;
        let index = passengers.iter().position(|&p| p == id)?;
        let vehicle = self.entity_store.living.get(&vehicle_id);
        let non_living = self.non_living_store.get(vehicle_id);
        // `getDimensions(getPose())`'s height, which the local player's
        // crouch, swim or glide and a remote player's crouch lower.
        // TODO: a sleeping or dying vehicle's 0.2 (`SLEEPING_DIMENSIONS`,
        // `Avatar.POSES`), and a living vehicle's size, age and `scale`
        // (`living_entity_dimensions`, `getScale() * getAgeScale()`).
        let (position, vehicle_kind, yaw, height) = match (vehicle, non_living) {
            (Some(v), _) => (
                *v.position,
                v.entity_type,
                v.look_dir.y_rot_deg(),
                v.crouched_height()
                    .unwrap_or(EntityDimensions::of(v.entity_type).height),
            ),
            (None, Some(v)) => (*v.position, v.kind, 0.0, 0.0),
            _ if vehicle_id == self.player.entity_id => (
                *self.player.position,
                EntityKind::Player,
                self.player.look_dir.y_rot_deg(),
                self.player.height() as f32,
            ),
            _ => {
                let kind = *self.entity_kinds.get(&vehicle_id)?;
                (
                    glam::DVec3::from(*self.entity_positions.get(&vehicle_id)?),
                    kind,
                    0.0,
                    EntityDimensions::of(kind).height,
                )
            }
        };
        let animal = crate::entity::is_animal(kind);
        let boat = vehicle.filter(|v| crate::entity::is_boat(v.entity_type));
        let point = match (boat, non_living) {
            (Some(v), _) => {
                crate::entity::boat::passenger_attachment(v, index, passengers.len(), animal)
            }
            (None, Some(v)) => v.passenger_attachment(index, kind),
            (None, None) => {
                EntityDimensions::passenger_attachment(vehicle_kind, height, index, yaw)
            }
        };
        let full = passengers.len() == crate::entity::boat::max_passengers(vehicle_kind);
        Some(Seat {
            feet: position + point - EntityDimensions::vehicle_attachment(kind, rider_yaw),
            // `EntityTypeTags.CAN_TURN_IN_BOATS` holds only the breeze.
            boat: boat
                .filter(|_| kind != EntityKind::Breeze)
                .map(|v| BoatSeat {
                    // `AbstractBoat.calculatePassengerBodyYRot`.
                    body: if animal && full {
                        yaw + if id % 2 == 0 { 90.0 } else { 270.0 }
                    } else {
                        yaw
                    },
                    delta_rotation: v.boat_sim.delta_rotation,
                }),
        })
    }

    /// Vanilla `rideTick` for the local player: `positionRider` seats it,
    /// and a boat turns it with itself (it's the authoritative instance)
    /// and holds its yaw within reach (`AbstractBoat.positionRider`).
    pub fn position_local_rider(&mut self) {
        let Some(vehicle_id) = self.riding_vehicle_id else {
            return;
        };
        let yaw = self.player.look_dir.y_rot_deg();
        let Some(seat) = self.seat(vehicle_id, self.player.entity_id, EntityKind::Player, yaw)
        else {
            return;
        };
        self.player.position = seat.feet.into();
        if let Some(boat) = seat.boat {
            let turned = clamp_rider_yaw(yaw + boat.delta_rotation, boat.body);
            self.rider_yaw_turn = turned - yaw;
            self.player.body_y_rot = boat.body;
            self.player.look_dir = LookDirection::new(turned, self.player.look_dir.x_rot_deg());
        }
    }

    /// Each passenger's vehicle.
    fn rider_vehicles(&self) -> HashMap<i32, i32> {
        self.vehicle_passengers
            .iter()
            .flat_map(|(&vehicle, riders)| riders.iter().map(move |&rider| (rider, vehicle)))
            .collect()
    }

    /// [`Self::rider_vehicles`] with the local player's vehicle in it.
    pub(crate) fn every_rider_vehicle(&self) -> HashMap<i32, i32> {
        let mut vehicle_of = self.rider_vehicles();
        if let Some(vehicle) = self.riding_vehicle_id {
            vehicle_of.insert(self.player.entity_id, vehicle);
        }
        vehicle_of
    }

    /// The passengers other than the local player, each with its vehicle,
    /// that are or ride on something non-living (`with_non_living`), and so
    /// are seated once the non-living entities have ticked, or not; vehicles
    /// before their riders, as `tickPassenger` recurses.
    fn remote_riders(
        &self,
        vehicle_of: &HashMap<i32, i32>,
        with_non_living: bool,
    ) -> Vec<(i32, i32)> {
        let non_living = |id: i32| self.non_living_store.get(id).is_some();
        let mut riders: Vec<(i32, i32)> = vehicle_of
            .iter()
            .filter(|&(&rider, _)| {
                rider != self.player.entity_id
                    && (non_living(rider) || vehicle_chain(vehicle_of, rider).any(non_living))
                        == with_non_living
            })
            .map(|(&rider, &vehicle)| (rider, vehicle))
            .collect();
        riders.sort_by_key(|&(rider, _)| vehicle_chain(vehicle_of, rider).count());
        riders
    }

    /// The start of `rideTick` for the non-living passengers, before they
    /// tick.
    pub fn drop_non_living_rider_motion(&mut self) {
        for &rider in self.vehicle_passengers.values().flatten() {
            self.non_living_store.drop_motion(rider);
        }
    }

    /// Vanilla `rideTick` for the passengers that are non-living or ride a
    /// non-living vehicle, after those tick (`ClientLevel.tickPassenger`),
    /// each vehicle seated before its riders.
    // TODO: the local player riding a non-living vehicle is seated with the
    // living riders, before that vehicle ticks.
    pub fn position_non_living_riders(&mut self) {
        for (id, vehicle_id) in self.remote_riders(&self.rider_vehicles(), true) {
            match self.non_living_store.get(id) {
                Some(e) => {
                    if let Some(seat) = self.seat(vehicle_id, id, e.kind, e.y_rot) {
                        self.non_living_store.seat(id, seat.feet);
                    }
                }
                None => self.seat_living_rider(vehicle_id, id),
            }
        }
    }

    /// Vanilla `rideTick` for every other living passenger of a living
    /// vehicle, after the vehicles tick: seated, and in a boat held to it
    /// (`AbstractBoat.clampRotation`).
    pub fn position_remote_riders(&mut self) {
        for (id, vehicle_id) in self.remote_riders(&self.rider_vehicles(), false) {
            self.seat_living_rider(vehicle_id, id);
        }
    }

    /// `rideTick` for a living passenger: seated, and in a boat held to it.
    fn seat_living_rider(&mut self, vehicle_id: i32, id: i32) {
        let Some(e) = self.entity_store.living.get(&id) else {
            return;
        };
        let Some(seat) = self.seat(vehicle_id, id, e.entity_type, e.look_dir.y_rot_deg()) else {
            return;
        };
        let Some(e) = self.entity_store.living.get_mut(&id) else {
            return;
        };
        e.position = seat.feet.into();
        let Some(boat) = seat.boat else {
            return;
        };
        e.body_y_rot_deg = boat.body;
        if e.player_uuid.is_some() {
            let yaw = clamp_rider_yaw(e.look_dir.y_rot_deg(), boat.body);
            e.look_dir = LookDirection::new(yaw, e.look_dir.x_rot_deg());
        } else {
            // A mob faces the boat's way and `clampHeadRotationToBody`
            // holds its head within the default 75 degrees.
            e.look_dir = LookDirection::new(boat.body, e.look_dir.x_rot_deg());
            let delta = crate::entity::wrap_degrees(boat.body - e.head_y_rot_deg);
            e.head_y_rot_deg += delta - delta.clamp(-75.0, 75.0);
        }
    }

    /// Boxes the player collides with (`Level.getEntityCollisions`): boats
    /// and shulkers, other than its own vehicle and who rides along.
    pub fn collidable_entity_boxes(&self) -> Vec<crate::physics::aabb::Aabb> {
        let vehicle = self.riding_vehicle_id;
        let riders = vehicle.and_then(|id| self.vehicle_passengers.get(&id));
        self.entity_store
            .living
            .iter()
            .filter(|(id, _)| {
                Some(**id) != vehicle && !riders.is_some_and(|riders| riders.contains(id))
            })
            .filter_map(|(_, e)| crate::entity::solid_box(e))
            .collect()
    }

    /// What the player collides with besides blocks
    /// (`Entity.collectAllColliders`): the entities in the way, and the
    /// world border when close to it.
    // TODO: vanilla tests the box stretched along the move, which only
    // differs for a player moving more than 0.4 of a block a tick.
    pub fn collidable_player_boxes(&self) -> Vec<crate::physics::aabb::Aabb> {
        let mut boxes = self.collidable_entity_boxes();
        if !crate::player::is_spectator(self.player.game_mode) {
            boxes.extend(
                self.world_border
                    .collision_boxes(*self.player.position, &self.player.bounding_box())
                    .into_iter()
                    .flatten(),
            );
        }
        boxes
    }

    /// What the boat the player steers collides with
    /// (`AbstractBoat.canVehicleCollide`): other boats and pushable mobs, but
    /// not its own passengers.
    pub fn boat_colliders(&self, boat_id: i32) -> Vec<crate::physics::aabb::Aabb> {
        let passengers = self.vehicle_passengers.get(&boat_id);
        let mut boxes: Vec<crate::physics::aabb::Aabb> = self
            .entity_store
            .living
            .iter()
            .filter(|(id, _)| **id != boat_id && !passengers.is_some_and(|p| p.contains(id)))
            .filter_map(|(_, e)| crate::entity::boat_collider(e, self.tab_list.is_spectator(e)))
            .collect();
        // `AbstractMinecart.isPushable`.
        boxes.extend(
            self.non_living_store
                .entities()
                .filter(|&(id, e)| {
                    is_minecart(e.kind) && !passengers.is_some_and(|p| p.contains(&id))
                })
                .map(|(_, e)| EntityDimensions::of(e.kind).make_bounding_box(*e.position)),
        );
        if let Some(boat) = self.entity_store.living.get(&boat_id) {
            let bounding_box = crate::entity::standing_box(boat);
            boxes.extend(
                self.world_border
                    .collision_boxes(*boat.position, &bounding_box)
                    .into_iter()
                    .flatten(),
            );
        }
        boxes
    }

    // TODO: vanilla scales each distance by `getScale()` (the `scale`
    // attribute, not read yet) and reads the camera entity's, which differs
    // while spectating a mob.
    pub fn third_person_distance(&self) -> f32 {
        detached_distance(
            self.player.camera_distance,
            self.riding_vehicle().map(|vehicle| vehicle.camera_distance),
        )
    }

    /// The action bar's text and age in ticks while it's up.
    pub fn shown_action_bar(&self) -> Option<(&[crate::ui::text::TextSpan], u64)> {
        let (spans, tick) = self.action_bar.as_ref()?;
        let age = self.tick_count.wrapping_sub(*tick);
        (age < crate::ui::hud::ACTION_BAR_TICKS).then_some((spans.as_slice(), age))
    }

    /// A server dialog, or the confirm screen one raised, is the top screen.
    /// Vanilla runs no key mapping while a screen is up, and the screens under
    /// it neither draw nor take input.
    pub fn dialog_open(&self) -> bool {
        self.server_dialog.is_some()
            || self.pack_prompt.is_some()
            || self.chat.has_pending_modal_prompt()
    }

    /// The world, not a screen, chat or the pause menu, takes pointer input.
    pub fn world_has_pointer(&self) -> bool {
        !self.paused
            && !self.dead
            && !self.full_screen_open()
            && !self.gui_open()
            && !self.chat.is_open()
    }

    /// The open screen's panel when it has vanilla's `EffectsInInventory`
    /// (the inventory and creative screens).
    fn effects_screen_panel(
        &self,
        sw: f32,
        sh: f32,
        gs: f32,
    ) -> Option<crate::ui::container::Panel> {
        if self.dialog_open() {
            None
        } else if self.creative_inventory_open {
            Some(crate::ui::creative_inventory::panel(sw, sh, gs))
        } else if self.inventory_open {
            let x_offset = crate::ui::recipe_book::main_x_offset(
                &self.recipe_book,
                crate::recipe::RecipeBookType::Crafting,
                sw,
                gs,
            );
            Some(crate::ui::inventory::panel(sw, sh, gs, x_offset))
        } else {
            None
        }
    }

    /// The open screen's `EffectsInInventory` elements, for it to draw over
    /// its panel, and the tooltip to draw last.
    fn screen_effects(
        &self,
        sw: f32,
        sh: f32,
        gs: f32,
        cursor: (f32, f32),
        spans_width_fn: crate::ui::common::SpansWidthFn<'_>,
    ) -> (Vec<MenuElement>, Option<Vec<TooltipLine>>) {
        let mut effects = Vec::new();
        let tooltip = self.effects_screen_panel(sw, sh, gs).and_then(|panel| {
            crate::ui::effects_in_inventory::push(
                &mut effects,
                &panel,
                sw,
                cursor,
                &self.player.effects,
                self.tick_rate.tick_rate(),
                spans_width_fn,
            )
        });
        (effects, tooltip)
    }

    /// The death or win screen, which cover the whole screen and take every
    /// input.
    pub fn full_screen_open(&self) -> bool {
        self.death_screen_open || self.win_screen.is_some()
    }

    pub fn gui_open(&self) -> bool {
        self.in_game_ui() || self.dialog_open() || self.game_mode_switcher.is_some()
    }

    /// Vanilla `Screen.isInGameUi`: the open screen is a container or a sign.
    fn in_game_ui(&self) -> bool {
        self.inventory_open
            || self.creative_inventory_open
            || self.open_container.is_some()
            || self.sign_editor.is_some()
    }

    /// The sign block at `pos`, if that's what is there.
    fn sign_block_at(&self, pos: BlockPos) -> Option<crate::world::block_entity::SignBlock> {
        let data = block_state_data_at(self, pos);
        crate::world::block_entity::SignBlock::of(data.id(), data.properties())
    }

    /// `ClientPacketListener.handleOpenSignEditor`: the editor for the sign
    /// at `pos`, or `None` (and a warning) when there's no sign there.
    pub fn sign_editor_for(
        &self,
        pos: BlockPos,
        is_front_text: bool,
    ) -> Option<crate::ui::sign_edit::SignEditState> {
        let texts = self
            .chunk_store
            .block_entities
            .get(&pos)
            .and_then(|be| be.sign.as_deref());
        let (Some(texts), Some(block)) = (texts, self.sign_block_at(pos)) else {
            tracing::warn!("Ignoring openTextEdit on an invalid entity at {pos:?}");
            return None;
        };
        Some(crate::ui::sign_edit::SignEditState::new(
            pos,
            is_front_text,
            block,
            texts.face(is_front_text),
        ))
    }

    /// `AbstractSignEditScreen.removed`: the lines go to the server however
    /// the screen closes.
    pub fn close_sign_editor(&mut self, packet_tx: &crate::net::sender::PacketSender) {
        if let Some(editor) = self.sign_editor.take() {
            packet_tx.send(GamePacket::SignUpdate {
                pos: editor.pos.into(),
                is_front_text: editor.is_front_text,
                lines: editor.messages,
            });
        }
    }

    /// `AbstractSignEditScreen.setMessage`: the sign shows the lines as
    /// they're typed.
    fn apply_sign_edit(&mut self) {
        let Some(editor) = &self.sign_editor else {
            return;
        };
        let Some(texts) = self
            .chunk_store
            .block_entities
            .get_mut(&editor.pos)
            .and_then(|be| be.sign.as_deref_mut())
        else {
            return;
        };
        let face = texts.face_mut(editor.is_front_text);
        for (message, line) in face.messages.iter_mut().zip(&editor.messages) {
            *message = crate::chat_component::Component::text(line.as_str());
        }
    }

    /// `AbstractSignEditScreen.isValid`: the sign is still there and within
    /// reach.
    fn sign_edit_valid(&self) -> bool {
        self.sign_editor.as_ref().is_none_or(|editor| {
            self.chunk_store
                .block_entities
                .get(&editor.pos)
                .is_some_and(|be| be.sign.is_some())
                && crate::player::interaction::within_block_interaction_range(
                    self.player.eye_pos().into(),
                    editor.pos,
                    &self.player.attributes,
                    crate::player::is_creative(self.player.game_mode),
                    self.block_registry.protocol(),
                    4.0,
                )
        })
    }

    /// The container menu the player currently has open (0 = survival
    /// inventory), if any.
    pub fn open_menu_id(&self) -> Option<i32> {
        if let Some(c) = &self.open_container {
            Some(c.id)
        } else if self.inventory_open || self.creative_inventory_open {
            Some(0)
        } else {
            None
        }
    }

    /// The currently open menu's slots: the open container's, else the player
    /// inventory's.
    pub fn menu_slots(&self) -> &[pomme_item::ItemStack] {
        match &self.open_container {
            Some(c) => &c.slots,
            None => self.player.inventory.slots(),
        }
    }

    /// Set a slot of the currently open menu. Container slots backing the
    /// player inventory mirror into it, so the hotbar and a reopened
    /// inventory stay in sync.
    pub fn set_menu_slot(&mut self, index: usize, item: pomme_item::ItemStack) {
        match &mut self.open_container {
            Some(c) => {
                let Some(s) = c.slots.get_mut(index) else {
                    return;
                };
                *s = item.clone();
                if index == 0
                    && let Some(stonecutter) = &mut c.stonecutter
                {
                    stonecutter.input_set(&mut c.slots, &mut c.data[0], &self.recipe_book);
                }
                if index <= CARTOGRAPHY_RESULT_SLOT && c.screen == ContainerScreen::CartographyTable
                {
                    cartography_table::slots_changed(&mut c.slots);
                }
                if let Some(loom) = &mut c.loom {
                    let source = PatternSource {
                        registries: &self.registries,
                        tags: &self.banner_pattern_tags,
                    };
                    loom.slot_set(index, &mut c.slots, &mut c.data[0], source);
                }
                if index < 2
                    && let Some(merchant) = &mut c.merchant
                {
                    merchant.update_sell_item(&mut c.slots);
                }
                let inv = c.inv_slots();
                if inv.contains(&index) {
                    self.player.inventory.set_slot(index - inv.start + 9, item);
                }
            }
            None => self.player.inventory.set_slot(index, item),
        }
    }

    /// Re-mirror the inventory-backed slots into the open container after a
    /// direct player-inventory update.
    pub fn sync_container_from_inventory(&mut self) {
        let Some(c) = &mut self.open_container else {
            return;
        };
        let inv = c.inv_slots();
        for i in inv.clone() {
            c.slots[i] = self.player.inventory.slot(i - inv.start + 9).clone();
        }
    }

    /// Record the open container's latest server state id.
    pub fn set_container_state_id(&mut self, state_id: u32) {
        if let Some(c) = &mut self.open_container {
            c.state_id = state_id;
        }
    }

    /// Opens the player's inventory, the creative one in creative mode.
    pub fn open_inventory(&mut self) {
        if crate::player::is_creative(self.player.game_mode) {
            self.open_creative_inventory();
        } else {
            self.inventory_open = true;
        }
    }

    pub fn open_creative_inventory(&mut self) {
        self.creative_inventory_open = true;
        self.creative_listener_added = true;
        self.creative_state.reopen();
    }

    /// Closes whichever inventory or container menu is open.
    pub fn close_inventory(&mut self) {
        if self.creative_inventory_open {
            self.close_creative_inventory();
        } else {
            self.close_menu();
        }
    }

    pub fn close_creative_inventory(&mut self) {
        self.creative_inventory_open = false;
        self.creative_state.reset_interaction();
        self.reset_bundle_hover();
    }

    /// Forgets the hovered bundle and its selection, as a closing screen does.
    fn reset_bundle_hover(&mut self) {
        self.bundle_selection = None;
        self.bundle_hovered = None;
        self.bundle_scroll = (0.0, 0.0);
    }

    /// Close whichever container menu is open. Clears the carried stack
    /// (vanilla switches to the inventory menu, whose carried stack is empty;
    /// the server returns the items via inventory sync) and any in-flight
    /// gesture so a stale drag can't commit on reopen.
    pub fn close_menu(&mut self) {
        self.inventory_open = false;
        self.open_container = None;
        self.cursor_item = pomme_item::ItemStack::Empty;
        self.inv_drag = None;
        self.inv_last_click = None;
        self.reset_bundle_hover();
        self.recipe_book_ui
            .reset_for_closed_screen(&mut self.recipe_book);
    }

    pub fn recipe_book_screen_active(&self) -> bool {
        self.inventory_open
            || matches!(
                self.open_container.as_ref(),
                Some(container)
                    if matches!(
                        container.screen,
                        ContainerScreen::CraftingTable | ContainerScreen::Furnace(_)
                    )
            )
    }

    /// The entry selected in the bundle at `slot` of `menu`.
    fn selected_bundle_item(&self, menu: i32, slot: u16) -> i32 {
        self.bundle_selection
            .filter(|(m, s, _)| *m == menu && *s == slot)
            .map_or(crate::ui::bundle::NO_SELECTION, |(_, _, i)| i)
    }

    /// What a click in `menu` reads of the hovered bundle's selection.
    fn bundle_click(&self, menu: i32) -> BundleClick {
        BundleClick {
            selection: self
                .bundle_selection
                .filter(|(m, _, _)| *m == menu)
                .map(|(_, slot, selected)| (slot, selected)),
            ..Default::default()
        }
    }

    /// A click's side of [`Self::bundle_click`]: the selection it reset and
    /// the sound it made.
    fn finish_bundle_click(
        &mut self,
        menu: i32,
        bundle: BundleClick,
        audio: &crate::audio::AudioEngine,
    ) {
        if bundle.selection.is_none() && self.bundle_selection.is_some_and(|(m, _, _)| m == menu) {
            self.bundle_selection = None;
        }
        if let Some(sound) = bundle.sound {
            sound.play(audio, self.player.position);
        }
    }

    /// A server update replaced the stack in `slot` of `menu` (every slot when
    /// `None`), dropping any bundle selection it carried.
    pub fn drop_bundle_selection(&mut self, menu: i32, slot: Option<u16>) {
        if self
            .bundle_selection
            .is_some_and(|(m, s, _)| m == menu && slot.is_none_or(|slot| slot == s))
        {
            self.bundle_selection = None;
        }
    }

    /// Replaces any open server dialog; false (logged) when `reference`
    /// doesn't resolve to a dialog.
    pub fn open_server_dialog(
        &mut self,
        reference: crate::ui::server_dialog::DialogReference,
    ) -> bool {
        match crate::ui::server_dialog::ServerDialogState::open(
            reference,
            &self.dialog_registry,
            &self.server_links,
        ) {
            Ok(dialog) => {
                self.server_dialog = Some(dialog);
                true
            }
            Err(error) => {
                tracing::warn!("Could not open server dialog: {error}");
                false
            }
        }
    }

    /// A focused text field (anvil rename, creative search) is capturing
    /// keyboard input: letter/digit keys must type instead of acting as
    /// hotkeys. The anvil field is editable only while its input slot is
    /// filled, matching vanilla.
    pub fn wants_text_input(&self) -> bool {
        if self.sign_editor.is_some() {
            return true;
        }
        if self
            .server_dialog
            .as_ref()
            .is_some_and(|dialog| dialog.wants_text_input())
        {
            return true;
        }
        if self.creative_inventory_open {
            return self.creative_state.tab.captures_typing();
        }
        if self.recipe_book_screen_active() && self.recipe_book_ui.captures_typing() {
            return true;
        }
        matches!(
            &self.open_container,
            Some(c) if c.screen == ContainerScreen::Anvil
                && c.slots.first().is_some_and(|s| s.is_present())
        )
    }

    /// Escape on the chat screen; true when it closed chat and the cursor
    /// should be recaptured.
    pub fn escape_chat(&mut self) -> bool {
        use crate::ui::chat::ChatEscape;
        match self.chat.handle_escape() {
            ChatEscape::Closed => true,
            ChatEscape::WakeUp => {
                self.stop_sleeping_requested = true;
                false
            }
            ChatEscape::Handled => false,
        }
    }

    /// Clears the bed state and screen a reconfiguration would destroy.
    pub(crate) fn reset_sleep_for_level_teardown(&mut self) {
        self.player.reset_sleep_for_level_teardown();
        self.stop_sleeping_requested = false;
        if self.chat.is_in_bed() {
            self.chat
                .close(crate::ui::chat::ChatExitReason::Interrupted);
        }
    }

    /// Closes the death screen and its confirm, and re-arms the respawn send.
    pub fn reset_death_screen(&mut self) {
        self.death_screen_open = false;
        self.death_screen_ticks = 0;
        self.death_confirm = false;
        self.death_confirm_ticks = 0;
        self.respawn_sent = false;
    }

    /// No menu (pause, inventory, chat) is capturing input.
    pub fn input_live(&self) -> bool {
        !self.paused
            && !self.full_screen_open()
            && !self.gui_open()
            && !self.chat.is_open()
            && self.benchmark_result.is_none()
            && self.chunk_load_result.is_none()
    }

    /// F3-family debug chords; these fire even while a menu is open, matching
    /// vanilla KeyboardHandler. Returns true if handled. The overlay itself
    /// toggles in [`Self::handle_f3_release`], not here.
    // TODO: vanilla gates hitbox/border/copy chords on the server's
    // reducedDebugInfo flag, which pomme doesn't track yet.
    pub fn handle_debug_key(
        &mut self,
        code: winit::keyboard::KeyCode,
        f3_held: bool,
        bindings: &KeyBindings,
        menu: &mut crate::ui::menu::MainMenu,
        connection: &ConnectionHandle,
    ) -> bool {
        let input = InputKey::Keyboard(code);
        if bindings.is_debug_modifier_or_overlay(code) {
            // Consumed, but acts on release so chords can suppress it.
            return true;
        }
        if !f3_held {
            return false;
        }
        let handled = match code {
            _ if bindings.matches(Action::DebugReloadChunks, &input) => {
                self.pending_chunk_reload = true;
                self.debug_feedback("Reloading all chunks");
                true
            }
            // TODO: F3+B show hitboxes (no entity hitbox renderer yet)
            _ if bindings.matches(Action::DebugCopyLocation, &input) => {
                // Vanilla also crashes the game when held for 10s; not ported.
                let p = &self.player;
                let cmd = format!(
                    "/execute in {} run tp @s {:.2} {:.2} {:.2} {:.2} {:.2}",
                    self.dimension,
                    p.position.x,
                    p.position.y,
                    p.position.z,
                    p.look_dir.y_rot_deg(),
                    p.look_dir.x_rot_deg(),
                );
                if common::set_clipboard(&cmd) {
                    self.debug_feedback("Copied location to clipboard");
                }
                true
            }
            _ if bindings.matches(Action::DebugClearChat, &input) => {
                self.chat.clear_messages();
                true
            }
            _ if bindings.matches(Action::DebugChunkBorders, &input) => {
                self.show_chunk_borders = !self.show_chunk_borders;
                self.debug_feedback(if self.show_chunk_borders {
                    "Chunk borders: shown"
                } else {
                    "Chunk borders: hidden"
                });
                true
            }
            _ if bindings.matches(Action::DebugAdvancedTooltips, &input) => {
                self.debug_feedback(if menu.toggle_advanced_item_tooltips(bindings) {
                    "Advanced tooltips: shown"
                } else {
                    "Advanced tooltips: hidden"
                });
                true
            }
            _ if bindings.matches(Action::DebugCopyData, &input) => {
                // TODO: entity variant and server-side NBT query (vanilla
                // copyRecreateCommand with addNbt/pullFromServer)
                if let Some(HitResult::Block(t)) = self.interaction.target {
                    let state = self.chunk_store.get_block_state(
                        t.block_pos.x,
                        t.block_pos.y,
                        t.block_pos.z,
                    );
                    let block_state_data = self.block_registry.block_state_data(state);
                    let props = block_state_data
                        .properties()
                        .entries()
                        .map(|(k, v)| format!("{k}={v}"))
                        .collect::<Vec<_>>()
                        .join(",");
                    let block = block_state_data.id();
                    let desc = if props.is_empty() {
                        block.to_string()
                    } else {
                        format!("{block}[{props}]")
                    };
                    let cmd = format!(
                        "/setblock {} {} {} {desc}",
                        t.block_pos.x, t.block_pos.y, t.block_pos.z
                    );
                    if common::set_clipboard(&cmd) {
                        self.debug_feedback("Copied client-side block data to clipboard");
                    }
                }
                true
            }
            _ if bindings.matches(Action::DebugGameModeSwitcher, &input) => {
                if let Some(switcher) = &mut self.game_mode_switcher {
                    switcher.cycle();
                } else if self.input_live() {
                    // Sent unconditionally on apply; the server refuses
                    // without permission.
                    // TODO: gate on permission level once pomme tracks it
                    // (vanilla canSwitchGameMode / debug.gamemodes.error).
                    self.game_mode_switcher =
                        Some(crate::ui::game_mode_switcher::GameModeSwitcherState::open(
                            self.player.game_mode,
                            self.previous_game_mode,
                        ));
                }
                true
            }
            _ if bindings.matches(Action::DebugSpectate, &input) => {
                // Sent unconditionally; the server refuses without permission.
                let target = if self.player.game_mode != crate::player::SPECTATOR {
                    crate::player::SPECTATOR
                } else {
                    self.previous_game_mode
                        .filter(|mode| *mode <= crate::player::SPECTATOR)
                        .unwrap_or(crate::player::CREATIVE)
                };
                connection.packet_tx.send(GamePacket::ChangeGameMode {
                    mode: u32::from(target),
                });
                true
            }
            _ if bindings.matches(Action::DebugDebugOptions, &input) => {
                if self.options_from_game && menu.is_debug_options() {
                    menu.close_debug_options(bindings);
                } else if self.options_from_game || self.input_live() {
                    // TODO: vanilla also closes the pause menu, chat or a
                    // container screen to open it (`canInterruptScreen`).
                    menu.open_debug_options(bindings);
                    self.options_from_game = true;
                    self.options_close_to_game = true;
                    self.paused = true;
                }
                true
            }
            _ if bindings.matches(Action::DebugChunkOcclusion, &input) => {
                // Pomme-specific: chunk occlusion culling toggle.
                self.chunk_occlusion_enabled = !self.chunk_occlusion_enabled;
                // Force the throttled recompute to run next frame so the
                // toggle takes effect.
                self.vis_valid = false;
                tracing::info!("Chunk occlusion: {}", self.chunk_occlusion_enabled);
                true
            }
            _ if bindings.matches(Action::DebugDumpVersion, &input) => {
                self.debug_feedback("Client version info:");
                self.chat.push_message(vec![crate::ui::text::TextSpan::new(
                    format!("Pomme Client {}", env!("CARGO_PKG_VERSION")),
                    [1.0, 1.0, 1.0, 1.0],
                )]);
                true
            }
            // TODO: F3+P pause-on-lost-focus,
            // F3+S dump dynamic textures, F3+T resource pack reload,
            // F3+L profiler, F3+1..4 debug charts (no backing features)
            _ => false,
        };
        self.f3_chord_consumed |= handled;
        handled
    }

    /// A key's release in game: the overlay toggles on F3 release, unless a
    /// chord consumed it, in every in-game sub-state.
    pub fn on_key_released(
        &mut self,
        code: winit::keyboard::KeyCode,
        input: &crate::app::input::InputState,
        connection: &ConnectionHandle,
    ) {
        let overlay = input.key_bindings.matches_key(Action::ToggleOverlay, code);
        let modifier = input.key_bindings.matches_key(Action::DebugModifier, code);
        if overlay || modifier {
            let f3_held = input.action_held(Action::DebugModifier);
            self.handle_f3_release(overlay, modifier, f3_held, connection);
        }
    }

    /// Settle debug releases once all modifiers are up. Chords suppress the
    /// overlay toggle; releasing a modifier applies an open game-mode switcher.
    pub fn handle_f3_release(
        &mut self,
        overlay: bool,
        modifier: bool,
        modifier_held: bool,
        connection: &ConnectionHandle,
    ) {
        let Some(overlay) =
            debug_overlay_release(&mut self.debug_overlay_pending, overlay, modifier_held)
        else {
            return;
        };
        if modifier && let Some(switcher) = self.game_mode_switcher.take() {
            if switcher.selected != self.player.game_mode
                && switcher.selected <= crate::player::SPECTATOR
            {
                connection.packet_tx.send(GamePacket::ChangeGameMode {
                    mode: u32::from(switcher.selected),
                });
            }
            self.f3_chord_consumed = false;
            return;
        }
        if overlay && !self.f3_chord_consumed {
            self.show_debug = !self.show_debug;
        }
        if modifier {
            self.f3_chord_consumed = false;
        }
    }

    /// Yellow bold "[Debug]:" prefix plus a plain message, vanilla
    /// `debugFeedback`.
    fn debug_feedback(&mut self, message: &str) {
        use crate::ui::text::TextSpan;
        let yellow = [1.0, 1.0, 85.0 / 255.0, 1.0];
        let mut prefix = TextSpan::new("[Debug]:".into(), yellow);
        prefix.bold = true;
        self.chat.push_message(vec![
            prefix,
            TextSpan::new(" ".into(), [1.0, 1.0, 1.0, 1.0]),
            TextSpan::new(message.into(), [1.0, 1.0, 1.0, 1.0]),
        ]);
    }

    /// Vanilla `broadcastClientInformation`'s test on saving the options:
    /// what `ClientInformation` carries differs from the last one sent, or
    /// none has gone out in the game phase yet.
    fn client_information_outdated(
        &self,
        render_distance: u32,
        chat_options: crate::ui::chat::ChatOptions,
        skin_options: crate::ui::menu::SkinOptions,
    ) -> bool {
        !self.client_information_sent
            || self.last_render_distance != render_distance
            || self.client_options_changed(chat_options, skin_options)
    }

    /// Whether the chat or skin options `ClientInformation` carries differ
    /// from the last ones sent.
    fn client_options_changed(
        &self,
        chat_options: crate::ui::chat::ChatOptions,
        skin_options: crate::ui::menu::SkinOptions,
    ) -> bool {
        self.last_chat_visibility != chat_options.visibility
            || self.last_chat_colors != chat_options.colors
            || self.last_skin_options != skin_options
    }

    pub fn sync_client_information(
        &mut self,
        connection: &ConnectionHandle,
        render_distance: u32,
        chat_options: crate::ui::chat::ChatOptions,
        skin_options: crate::ui::menu::SkinOptions,
    ) {
        let render_changed = self.last_render_distance != render_distance;
        let options_changed = self.client_options_changed(chat_options, skin_options);
        self.last_render_distance = render_distance;
        self.last_chat_visibility = chat_options.visibility;
        self.last_chat_colors = chat_options.colors;
        self.last_skin_options = skin_options;
        self.client_information_sent = true;
        if render_changed {
            tracing::info!("Render distance changed to {render_distance}");
        }
        if options_changed {
            tracing::info!(
                visibility = ?chat_options.visibility,
                colors = chat_options.colors,
                skin = ?skin_options,
                "Client information options changed"
            );
        }

        connection.packet_tx.send(GamePacket::ClientInformation(
            crate::net::client_information(render_distance as u8, chat_options, skin_options),
        ));
    }

    /// Marks a whole column for remeshing as new content.
    pub(crate) fn mark_column_dirty(&mut self, pos: ChunkPos) {
        let full = section_mask(self.chunk_store.section_count());
        self.mesh_columns.mark(pos, full, false);
    }

    /// Drops `pos`'s scheduling state when it unloads, retiring its queued
    /// work.
    pub fn forget_mesh_column(&mut self, pos: ChunkPos) {
        if let Some(retired) = self.mesh_columns.forget(pos) {
            self.mesh_dispatcher.cancel(pos, retired);
        }
    }

    /// [`MeshColumns::first_unmeshed`] over the loaded columns.
    #[cfg(feature = "test-harness")]
    pub fn first_unmeshed_column(&self) -> Option<ChunkPos> {
        self.mesh_columns
            .first_unmeshed(self.chunk_store.loaded_positions(), |pos| {
                neighbourhood_lit(&self.chunk_store, &self.light_engine, pos)
            })
    }

    /// Forgets every column's scheduling state, for a new level or dispatcher.
    pub fn reset_mesh_columns(&mut self) {
        self.mesh_columns.reset();
    }

    /// Meshes every loaded column again from scratch, after the renderer
    /// dropped its meshes.
    pub fn rebuild_meshes(&mut self) {
        self.reset_mesh_columns();
        self.remesh_all_columns();
        self.pending_upload.clear();
        self.forget_visibility(occlusion_graph::Update::ClearSections);
        self.pending_load_rescan = true;
    }

    /// Drops every section's visibility and the last walk's result, as when
    /// the meshes go; `clear` says whether the walker keeps the columns.
    pub fn forget_visibility(&mut self, clear: occlusion_graph::Update) {
        self.walker.update(clear);
        self.vis_generation += 1;
        self.vis_walk_pending = false;
        self.section_vis_epoch.clear();
        self.clear_visibility();
        self.vis_valid = false;
    }

    /// Marks every loaded column for remeshing (F3+A).
    pub fn remesh_all_columns(&mut self) {
        let loaded: Vec<ChunkPos> = self.chunk_store.loaded_positions().collect();
        for pos in loaded {
            self.mark_column_dirty(pos);
        }
    }

    /// The chunk column the player stands in.
    pub fn player_chunk(&self) -> ChunkPos {
        ChunkPos::containing(BlockPos::containing(*self.player.position))
    }

    /// Runs one light update (vanilla `ClientLevel.update`, called per frame
    /// from `Minecraft.runTick`: drain queued light tasks, then
    /// `runLightUpdates`) and turns the resulting dirty scope into remesh
    /// work: columns whose chunk-load light applied remesh whole like chunk
    /// loads, individual lit sections remesh as edits.
    pub fn update_light(&mut self) {
        let mut dirty = crate::world::light::LightDirty::default();
        self.light_engine.poll(&mut self.chunk_store, &mut dirty);
        if dirty.columns.is_empty() && dirty.sections.is_empty() {
            return;
        }
        let mut bumped = HashSet::new();
        for &(x, z) in &dirty.columns {
            self.keep_column(ChunkPos::new(x, z));
            for p in crate::world::chunk::column_neighborhood(ChunkPos::new(x, z)) {
                if self.chunk_store.get_chunk(&p).is_some() {
                    bumped.insert(p);
                }
            }
        }
        for &pos in &bumped {
            self.mark_column_dirty(pos);
        }
        if !bumped.is_empty() {
            self.pending_load_rescan = true;
        }
        let min_section_y = self.chunk_store.min_section_y();
        let section_count = self.chunk_store.section_count();
        for key in &dirty.sections {
            let si = key.y - min_section_y;
            let col = ChunkPos::new(key.x, key.z);
            // Padding/out-of-range sections have no mesh; columns already
            // bumped above remesh wholesale anyway.
            if si < 0 || si >= section_count || bumped.contains(&col) {
                continue;
            }
            if self.chunk_store.get_chunk(&col).is_none() {
                continue;
            }
            self.enqueue_section_edit(col, si);
        }
    }

    /// Mark an edited section for remeshing as a recompile, ungated by
    /// visibility.
    pub fn enqueue_section_edit(&mut self, col: ChunkPos, si: i32) {
        self.mesh_columns.mark(col, section_bit(si), true);
    }

    /// Vanilla `compileSync` under `PrioritizeChunkUpdates.PLAYER_AFFECTED`:
    /// mesh and upload a column's player-edited sections on the spot so the
    /// edit shows the same frame. (Vanilla defaults to NONE/async, but
    /// pomme's async round-trip is several frames, which leaves a broken
    /// block visibly lingering after its crack overlay completes.) A section
    /// never compiled waits for its neighbours with the async meshes.
    // TODO: vanilla's edit lights before it compiles; here the light lands
    // in the next `update_light` and remeshes the sections again.
    pub fn mesh_sections_edit_now(
        &mut self,
        renderer: &mut Renderer,
        col: ChunkPos,
        sections: std::ops::Range<i32>,
    ) {
        let may_mesh_now =
            self.mesh_columns
                .may_mesh_edit_now(col, section_bits(sections.clone()), || {
                    neighbourhood_lit(&self.chunk_store, &self.light_engine, col)
                });
        if !may_mesh_now {
            for si in sections {
                self.enqueue_section_edit(col, si);
            }
            return;
        }
        // Older async results for these sections are rejected by the
        // buffer's per-section epoch gate (`ChunkMeshData::upload_epoch`).
        let mesh = self
            .mesh_dispatcher
            .mesh_sections_now(&self.chunk_store, col, sections, 0);
        self.apply_mesh_upload(renderer, mesh);
    }

    /// Collect the frame's ready meshes, upload as many as fit the frame's
    /// staging buffer in one coalesced GPU transfer (one fence wait, not one
    /// per mesh) and apply their CPU-side bookkeeping; the rest go first next
    /// frame. Shared with the loading phase, which streams the spawn chunks
    /// in before the game phase takes over.
    pub fn drain_and_upload_meshes(&mut self, renderer: &mut Renderer) {
        let mut batch = self.drain_meshes();
        let upload_start = std::time::Instant::now();
        renderer.upload_distant(self.distant.drain());
        let (wanted, gone) = renderer.take_distant_requests();
        self.distant.request(wanted, gone);
        let uploads = renderer.upload_chunk_meshes(&batch);
        self.pending_upload = batch.split_off(uploads.taken);
        for mesh in &mut batch {
            self.apply_mesh_bookkeeping(mesh);
        }
        self.last_update_phases.upload_ms = upload_start.elapsed().as_secs_f32() * 1000.0;
        self.apply_uploads(uploads);
        // Distant terrain gives way once a column's sections draw, not once
        // they load: the ring loaded around the view waits on its
        // neighbours to compile.
        let min_section = self.chunk_store.min_section_y();
        for mesh in &batch {
            let sections = self.compiled.get(&mesh.pos).copied().unwrap_or(0);
            renderer.set_distant_column_sections(mesh.pos, sections, min_section);
        }
    }

    /// The meshes still waiting to upload and then the frame's ready ones,
    /// stale ones dropped.
    pub fn drain_meshes(&mut self) -> Vec<ChunkMeshData> {
        let drain_start = std::time::Instant::now();
        let mut batch = std::mem::take(&mut self.pending_upload);
        for mesh in self.mesh_dispatcher.drain_results(batch.len()) {
            // Stale meshes count too: worker time spent is worker time spent.
            if let Some(bench) = &mut self.chunk_load_bench {
                bench.record_mesh(mesh.queue_ms, mesh.mesh_ms);
            }
            batch.push(mesh);
        }
        // Drop a mesh for a load of the chunk that has since unloaded
        // (uploading it would resurrect a column nothing cleans up). One
        // from an older generation still uploads: the buffer's epoch gate
        // keeps it from replacing anything newer, and its sections stay
        // dirty for the newer job.
        batch.retain(|mesh| {
            self.chunk_store.get_chunk(&mesh.pos).is_some()
                && self.mesh_columns.incarnation(mesh.pos) == Some(mesh.incarnation)
        });
        self.last_update_phases.mesh_drain_ms = drain_start.elapsed().as_secs_f32() * 1000.0;
        batch
    }

    /// Vanilla `SectionUpdateTracker.hasAllNeighbors` plus
    /// `LevelRenderer.isSectionCompiledAndVisible`: the section holding
    /// `camera_block` may only have compiled once its column's whole 3x3
    /// neighbourhood was loaded and lit, and it must have a mesh — an empty one
    /// counts, as vanilla's empty `CompiledSectionMesh` does.
    pub fn camera_section_ready(&self, camera_block: glam::IVec3) -> bool {
        let column = ChunkPos::containing(BlockPos::new(
            camera_block.x,
            camera_block.y,
            camera_block.z,
        ));
        let section = (camera_block.y - self.chunk_store.min_y()) >> 4;
        let compiled = self
            .compiled
            .get(&column)
            .is_some_and(|mask| mask & section_bit(section) != 0);
        neighbourhood_lit(&self.chunk_store, &self.light_engine, column) && compiled
    }

    /// Vanilla `ClientPacketListener.handleLogin`/`handleRespawn`: clear the
    /// loaded flag and start waiting for the new level.
    pub fn start_level_load(&mut self) {
        self.client_loaded = false;
        // TODO: vanilla gives a newly created singleplayer world a 500ms close
        // delay (`Minecraft.doWorldLoad`); Pomme can't tell a fresh world from
        // an opened one yet.
        let mut tracker = LevelLoadTracker::start_client_load(
            std::time::Duration::ZERO,
            std::time::Instant::now(),
        );
        // 1.20.1 and 1.20.2 have no LEVEL_CHUNKS_LOAD_START game event (1.20.4
        // added it), so nothing would ever move the tracker on; those clients
        // had the level from the login packet.
        if crate::version::session_protocol() < 765 {
            tracker.loading_packets_received();
        }
        self.level_load = Some(tracker);
    }

    /// Adopt a finished mesh's CPU-side state: its per-section visibility sets,
    /// epoch-guarded so a stale result can't overwrite a newer edit's
    /// visibility, and the sections it compiled. The upload can still starve
    /// a section afterwards, which `apply_uploads` takes back out.
    pub(crate) fn apply_mesh_bookkeeping(&mut self, mesh: &mut ChunkMeshData) {
        if let Some(t) = &mesh.timing {
            let ms = |d: std::time::Duration| d.as_secs_f32() * 1000.0;
            tracing::debug!(
                "edit remesh [{}, {}]: queue {:.1}ms + mesh {:.1}ms + drain {:.1}ms = {:.1}ms",
                mesh.pos.x,
                mesh.pos.z,
                ms(t.started_at - t.enqueued_at),
                ms(t.meshed_at - t.started_at),
                ms(t.meshed_at.elapsed()),
                ms(t.enqueued_at.elapsed()),
            );
        }
        let pos = mesh.pos;
        for (si, vis) in std::mem::take(&mut mesh.visibility) {
            let e = self.section_vis_epoch.entry((pos, si)).or_insert(0);
            if mesh.upload_epoch >= *e {
                *e = mesh.upload_epoch;
                self.walker
                    .update(occlusion_graph::Update::Section { pos, si, vis });
            }
        }
        let meshed = section_bits(mesh.replaced.clone());
        self.mesh_columns.meshed(pos, mesh.content_gen, meshed);
        *self.compiled.entry(pos).or_default() |= meshed;
    }

    /// Starved sections aren't drawn, so they aren't compiled; those with
    /// room come free for them are marked dirty again so the next rescan
    /// re-enqueues them.
    fn apply_uploads(&mut self, uploads: crate::renderer::chunk::buffer::ChunkUploads) {
        for (pos, sections) in uploads.starved {
            self.uncompile(pos, section_bits(sections));
        }
        for (pos, sections) in uploads.remesh {
            let bits = section_bits(sections);
            self.uncompile(pos, bits);
            self.mesh_columns.remark(pos, bits);
        }
    }

    fn uncompile(&mut self, pos: ChunkPos, bits: u32) {
        if let Some(mask) = self.compiled.get_mut(&pos) {
            *mask &= !bits;
        }
    }

    /// Upload a finished mesh and apply its bookkeeping. The sync edit path;
    /// the frame drain batches uploads instead.
    fn apply_mesh_upload(&mut self, renderer: &mut Renderer, mut mesh: ChunkMeshData) {
        self.apply_mesh_bookkeeping(&mut mesh);
        let uploads = renderer.upload_chunk_meshes(std::slice::from_ref(&mesh));
        self.apply_uploads(uploads);
    }

    /// Drive the cave-cull occlusion walk: apply a finished async walk to the
    /// per-column draw masks, then schedule the next one on 8-block camera
    /// movement or chunk loads (one at a time, off the main thread — vanilla's
    /// async, movement-gated cadence). The walk is rotation-independent;
    /// frustum culling runs per-frame on the GPU.
    pub fn update_visibility(
        &mut self,
        renderer: &mut Renderer,
        player_chunk: ChunkPos,
        loads_happened: bool,
    ) {
        // Before the camera is placed the frustum is meaningless, so trust
        // nothing and let the queue mesh everything nearest-first.
        if !self.position_set {
            if self.vis_valid {
                self.vis_valid = false;
                self.clear_visibility();
            }
            return;
        }

        // Apply a finished walk (its result lags a few frames, like vanilla's).
        if let Some(result) = self.walker.try_result()
            && result.generation == self.vis_generation
        {
            self.vis_walk_pending = false;
            let sections = self.chunk_store.section_count() as u32;
            self.mesh_gate = MeshGate::default();
            for &mask in result.in_view.values() {
                self.mesh_gate.add(mask, sections);
            }
            self.in_view_masks = result.in_view;
            self.vis_valid = true;
            renderer.set_chunk_visibility(result.draw);
        }

        // Schedule the next walk on 8-block movement, chunk loads, or an
        // invalidated result (`!vis_valid`, e.g. the F3+O toggle forcing a
        // recompute while stationary), one in flight.
        let eye = renderer.camera_render_position();
        let cam_bucket = (
            (eye.x / 8.0).floor() as i32,
            (eye.y / 8.0).floor() as i32,
            (eye.z / 8.0).floor() as i32,
        );
        if !self.vis_walk_pending
            && (!self.vis_valid || cam_bucket != self.last_vis_cam || loads_happened)
        {
            self.last_vis_cam = cam_bucket;
            self.vis_walk_pending = true;
            self.walker.walk(occlusion_graph::Walk {
                generation: self.vis_generation,
                cam_col: player_chunk,
                eye,
                planes: renderer.frustum_planes(),
                planes_wide: renderer.frustum_planes_dilated(occlusion_graph::VIS_MARGIN_RADIANS),
                min_y: self.chunk_store.min_y(),
                section_count: self.chunk_store.section_count(),
                occlusion: self.chunk_occlusion_enabled,
            });
        }
    }

    /// Drops the last walk's in-view masks and the totals made from them.
    pub(crate) fn clear_visibility(&mut self) {
        self.in_view_masks.clear();
        self.mesh_gate = MeshGate::default();
    }

    /// Publishes every loaded column's dirty sections to the mesh workers,
    /// re-meshing a whole column when the player's movement changes its LOD.
    /// Like vanilla, every section in render distance meshes regardless of
    /// visibility (occlusion gates only drawing), once its neighbour columns
    /// are loaded and lit, and the queue orders the backlog nearest-first.
    /// Runs every frame, publishing only when the work or the camera's
    /// 8-block bucket changed.
    pub fn rescan_mesh_jobs(&mut self, chunk_detail: u32) {
        let loaded: Vec<ChunkPos> = self.chunk_store.loaded_positions().collect();
        let player_chunk = self.player_chunk();
        let camera = *self.player.position;
        let dispatcher = &self.mesh_dispatcher;
        let requests = self.mesh_columns.requests(
            &loaded,
            camera,
            section_mask(self.chunk_store.section_count()),
            |pos| crate::app::core::chunk_lod(pos, player_chunk, chunk_detail),
            |pos| dispatcher.claimed_generation(pos),
            |pos| neighbourhood_lit(&self.chunk_store, &self.light_engine, pos),
        );
        if let Some(requests) = requests {
            self.mesh_dispatcher
                .publish(&self.chunk_store, camera, requests);
        }
    }
}

/// Vanilla `SectionUpdateTracker.hasAllNeighbors`: every column around
/// `column` is loaded with its light applied. `column` itself is asked too:
/// its light arrives with the chunk in vanilla and a moment after it here.
fn neighbourhood_lit(
    chunk_store: &ChunkStore,
    light_engine: &crate::world::light::LightWorker,
    column: ChunkPos,
) -> bool {
    crate::world::chunk::column_neighborhood(column)
        .all(|p| chunk_store.get_chunk(&p).is_some() && light_engine.light_on_in_column((p.x, p.z)))
}

/// The bits for several section indices.
pub(crate) fn section_bits(indices: impl IntoIterator<Item = i32>) -> u32 {
    indices
        .into_iter()
        .fold(0u32, |mask, si| mask | section_bit(si))
}

pub enum GameUpdateResult {
    None,
    ManualDisconnect,
    /// The death screen's Title Screen, which skips the server list.
    ExitToTitle,
    Disconnected {
        reason: String,
    },
}

enum ResultKind {
    Fps,
    ChunkLoad,
}

fn handle_chat_ui_action(
    action: ChatUiAction,
    core: &mut AppCore,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    match action {
        ChatUiAction::OpenUrl(url) => {
            let Ok(url) = crate::chat_component::parse_untrusted_url(url) else {
                return;
            };
            crate::util::open_url(&url);
        }
        ChatUiAction::OpenChatSettings => {
            game.chat.close_for_settings();
            core.menu.open_chat_settings(&core.input.key_bindings);
            game.options_from_game = true;
            game.paused = true;
        }
        ChatUiAction::RunCommand(command) => {
            handle_unattended_command(&command, connection, game);
        }
        ChatUiAction::RunCommandUnsigned(command) => {
            connection
                .packet_tx
                .send_raw(crate::net::chat::encode_outbound_command(&command));
        }
        ChatUiAction::Custom { id, payload } => connection.packet_tx.send_custom_click(id, payload),
        // The chat screen stays as the dialog's `previousScreen`.
        ChatUiAction::ShowDialog(dialog) => {
            game.open_server_dialog(crate::ui::server_dialog::DialogReference::Holder(dialog));
        }
    }
}

fn handle_unattended_command(command: &str, connection: &ConnectionHandle, game: &mut GameState) {
    use crate::net::commands::UnattendedCommandCheck;
    use crate::ui::chat::CommandConfirmationKind;

    let command = command.strip_prefix('/').unwrap_or(command);
    let check = game
        .command_tree
        .as_ref()
        .map_or(UnattendedCommandCheck::ParseErrors, |tree| {
            tree.verify_unattended(command)
        });
    match CommandConfirmationKind::for_check(check) {
        Some(kind) => game
            .chat
            .request_command_confirmation(command.to_owned(), kind),
        None => {
            connection
                .packet_tx
                .send_raw(crate::net::chat::encode_outbound_command(command));
            // `setScreen(screenAfterCommand)` re-adds ChatScreen, whose
            // `removed` resets the scroll.
            game.chat.reset_chat_scroll();
        }
    }
}

/// Finished F2 captures announce in chat (vanilla `screenshot.success`: the
/// bare filename, underlined), on the connect screen as in game.
pub(crate) fn announce_screenshots(gfx: &mut Gfx, game: &mut GameState) {
    // TODO: vanilla makes the filename a clickable open-file link; pomme chat
    // has no click handling yet.
    use crate::ui::text::TextSpan;
    for result in gfx.renderer.take_screenshot_messages() {
        let spans = match result {
            Ok(name) => {
                let mut file = TextSpan::new(name, common::WHITE);
                file.underline = true;
                vec![
                    TextSpan::new("Saved screenshot as ".into(), common::WHITE),
                    file,
                ]
            }
            Err(err) => vec![TextSpan::new(
                format!("Couldn't save screenshot: {err}"),
                common::WHITE,
            )],
        };
        game.chat.push_message(spans);
    }
}

/// Drops the dialog if the input just handled finished it, then carries out
/// the action it reported.
pub(crate) fn settle_server_dialog(
    action: Option<crate::ui::server_dialog::ServerDialogAction>,
    core: &mut AppCore,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    use crate::ui::server_dialog::ServerDialogAction;

    // Vanilla swaps in the after-action screen only where the click event
    // reaches `setScreen` (`DialogScreen.runAction`).
    let (activate, follow_up) = match action {
        None => (false, None),
        // `Screen.clickUrlAction`: the confirm screen replaces the dialog,
        // while opening the link straight away (or chat links being off)
        // leaves the screen alone.
        Some(ServerDialogAction::OpenUrl(url)) => match game.chat.request_open_url(url) {
            Some(action) => (false, Some(action)),
            None => (game.chat.has_pending_modal_prompt(), None),
        },
        // `ClientConfigurationPacketListenerImpl.createDialogAccess`.
        Some(ServerDialogAction::RunCommand(command)) if game.configuring => {
            tracing::warn!(
                "Commands are not supported in configuration phase, trying to run '{command}'"
            );
            (false, None)
        }
        Some(ServerDialogAction::RunCommand(command)) => {
            (true, Some(ChatUiAction::RunCommand(command)))
        }
        Some(ServerDialogAction::Custom { id, payload }) => {
            (true, Some(ChatUiAction::Custom { id, payload }))
        }
        // `showDialog` only warns when the dialog doesn't resolve, leaving the
        // current one up.
        Some(ServerDialogAction::ShowDialog(reference)) => {
            game.open_server_dialog(reference);
            (false, None)
        }
    };
    if activate && let Some(dialog) = game.server_dialog.as_mut() {
        dialog.activate();
    }
    if game
        .server_dialog
        .as_ref()
        .is_some_and(|dialog| dialog.is_finished())
    {
        game.server_dialog = None;
    }
    if let Some(action) = follow_up {
        handle_chat_ui_action(action, core, connection, game);
    }
}

/// The server dialog and the confirm screen a chat or dialog link opens over
/// it, with their clicks settled. The connecting screen shares it for
/// configuration-phase dialogs.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_server_screens(
    elements: &mut Vec<MenuElement>,
    sw: f32,
    sh: f32,
    gs: f32,
    core: &mut AppCore,
    gfx: &Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    // The client tick count, or `None` where the phase runs no game ticks.
    tick: Option<u64>,
    text_events: &[crate::ui::text_edit::TextInputEvent],
) {
    // The pack prompt replaces whatever screen was up until it's answered.
    if let Some(prompt) = game.pack_prompt.as_mut() {
        elements.push(MenuElement::BlurBackground);
        let cursor = core.input.cursor_pos();
        if prompt.build(
            elements,
            sw,
            sh,
            gs,
            cursor,
            core.input.left_just_pressed(),
            &|spans| gfx.renderer.menu_spans_width(spans, common::FONT_SIZE),
        ) {
            core.audio.play_ui_click();
        }
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
        return;
    }

    let modal_open = game.chat.has_pending_modal_prompt();
    if let Some(dialog) = game.server_dialog.as_mut() {
        // The dialog types while it is the top screen; a confirm screen over
        // it takes the keyboard instead.
        if !modal_open {
            let fs = common::FONT_SIZE * gs;
            dialog.handle_text_input(text_events, gs, &|s| gfx.renderer.menu_text_width(s, fs));
        }
        let scroll = core.input.consume_menu_scroll();
        if scroll != 0.0 && !modal_open {
            dialog.handle_scroll(scroll);
        }
        // Vanilla's `DialogScreen` keeps `Screen`'s blurred background.
        elements.push(MenuElement::BlurBackground);
        let action = dialog.build(
            elements,
            sw,
            sh,
            gs,
            crate::ui::server_dialog::WidgetInput {
                cursor: core.input.cursor_pos(),
                clicked: core.input.left_just_pressed() && !modal_open,
                held: core.input.left_held() && !modal_open,
                shift: core.input.shift_held(),
                activate: !modal_open
                    && (core.input.enter_pressed()
                        || core.input.key_just_pressed(winit::keyboard::KeyCode::Space)),
                arrow_steps: i32::from(
                    core.input
                        .key_just_pressed(winit::keyboard::KeyCode::ArrowRight),
                ) - i32::from(
                    core.input
                        .key_just_pressed(winit::keyboard::KeyCode::ArrowLeft),
                ),
                tick,
                advanced_tooltips: core.menu.options.advanced_item_tooltips,
            },
            &|t, s| gfx.renderer.menu_text_width(t, s),
            &|spans, s| gfx.renderer.menu_spans_width(spans, s),
        );
        if dialog.take_click_sound() {
            core.audio.play_ui_click();
        }
        settle_server_dialog(action, core, connection, game);
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    if game.chat.has_pending_modal_prompt() {
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        // `AbstractButton.onClick` plays the click; this is the same
        // last-frame hit test the modal presses with.
        if clicked && game.chat.hovering_clickable(cursor, false) {
            core.audio.play_ui_click();
        }
        if let Some(action) =
            game.chat
                .build_modal_prompt(elements, sw, sh, gs, cursor, clicked, &|spans, s| {
                    gfx.renderer.menu_spans_width(spans, s)
                })
        {
            handle_chat_ui_action(action, core, connection, game);
        }
        core.input.clear_just_pressed_actions();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
}

/// A key press while a server dialog is the top screen: Escape cancels it,
/// Tab cycles its text fields, and anything else types. A confirm screen the
/// dialog raised sits above it and answers Escape first.
pub(crate) fn server_dialog_key(
    code: winit::keyboard::KeyCode,
    event: &winit::event::KeyEvent,
    core: &mut AppCore,
    window: &winit::window::Window,
    connection: &ConnectionHandle,
    game: &mut GameState,
) {
    use winit::keyboard::KeyCode;

    if let Some(prompt) = game.pack_prompt.as_mut() {
        // `ConfirmScreen.keyPressed` answers Escape with `accept(false)`.
        if core.input.key_bindings.matches_key(Action::Close, code) {
            prompt.answer = Some(false);
            core.input.clear_action(input::Action::OpenMenu);
        } else {
            core.input.on_menu_key_event(event);
        }
        return;
    }
    if game.chat.has_pending_modal_prompt() {
        // `ConfirmScreen` answers Escape with `accept(false)`, which returns
        // to the screen under it.
        if core.input.key_bindings.matches_key(Action::Close, code) {
            game.escape_chat();
            core.input.clear_action(input::Action::OpenMenu);
            core.apply_cursor_grab(window, Some(game));
        } else {
            core.input.on_menu_key_event(event);
        }
        return;
    }
    match code {
        _ if core.input.key_bindings.matches_key(Action::Close, code) => {
            let action = game
                .server_dialog
                .as_mut()
                .and_then(|dialog| dialog.handle_escape());
            settle_server_dialog(action, core, connection, game);
            core.input.clear_action(input::Action::OpenMenu);
            core.apply_cursor_grab(window, Some(game));
        }
        KeyCode::Tab => {
            if let Some(dialog) = game.server_dialog.as_mut() {
                dialog.handle_tab(core.input.shift_held());
            }
        }
        _ => core.input.on_menu_key_event(event),
    }
}

/// Carry out the button/dismiss action a benchmark result overlay reported,
/// targeting the matching benchmark's result/upload fields.
fn apply_result_action(
    action: common::ResultAction,
    kind: ResultKind,
    status: Option<UploadStatus>,
    json: String,
    core: &mut AppCore,
    gfx: &Gfx,
    game: &mut GameState,
) {
    match action {
        common::ResultAction::StartUpload => {
            let handle = Some(upload_result(&core.tokio_rt, json));
            match kind {
                ResultKind::Fps => game.benchmark_upload = handle,
                ResultKind::ChunkLoad => game.chunk_load_upload = handle,
            }
        }
        common::ResultAction::Recopy => {
            if let Some(UploadStatus::Done { url, .. }) = status {
                common::set_clipboard(&url);
            }
        }
        common::ResultAction::Dismiss => {
            match kind {
                ResultKind::Fps => {
                    game.benchmark_result = None;
                    game.benchmark_upload = None;
                }
                ResultKind::ChunkLoad => {
                    game.chunk_load_result = None;
                    game.chunk_load_upload = None;
                }
            }
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        common::ResultAction::None => {}
    }
}

/// Starts the chunk-load benchmark at `rd`, from the pause menu or
/// `--chunk-bench`.
pub fn start_chunk_load(
    core: &mut AppCore,
    gfx: &Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    rd: u32,
) {
    game.chunk_load_bench = Some(ChunkLoadBench::new(
        rd,
        game.server_render_distance,
        core.menu.options.chunk_detail,
        BenchMode::Windowed {
            gpu: gfx.renderer.gpu_name().to_owned(),
            vulkan: gfx.renderer.api_version().to_owned(),
            resolution: (gfx.renderer.screen_width(), gfx.renderer.screen_height()),
        },
        *game.player.position,
    ));
    game.chunk_load_result = None;
    // Drop to the minimum render distance so the server unloads the far
    // chunks; the driver raises it to the target once the reset settles.
    apply_render_distance(core, game, connection, crate::benchmark::CHUNK_LOAD_MIN_RD);
}

/// Set the chunk-load benchmark's render distance and push it to the server
/// as it ramps the distance up and down.
fn apply_render_distance(
    core: &mut AppCore,
    game: &mut GameState,
    connection: &ConnectionHandle,
    rd: u32,
) {
    core.menu.set_bench_render_distance(rd);
    game.sync_client_information(
        connection,
        rd,
        core.menu.options.chat_options,
        core.menu.skin_options(),
    );
}

/// Puts back the render distance the chunk-load benchmark replaced, on the
/// server too.
fn end_chunk_load(core: &mut AppCore, game: &mut GameState, connection: &ConnectionHandle) {
    if let Some(rd) = core.menu.restore_bench_render_distance() {
        game.sync_client_information(
            connection,
            rd,
            core.menu.options.chat_options,
            core.menu.skin_options(),
        );
    }
}

/// Vanilla `ScrollWheelHandler.onMouseScroll` on one frame's (x, y) scroll,
/// folded to `BundleMouseActions`' wheel: vertical, else negated horizontal.
fn scroll_wheel(accumulated: &mut (f32, f32), (x, y): (f32, f32)) -> i32 {
    let step = |acc: &mut f32, delta: f32| {
        // `Math.signum`, which is 0 for 0 (Rust's `signum` isn't).
        if *acc != 0.0 && delta.partial_cmp(&0.0) != (*acc).partial_cmp(&0.0) {
            *acc = 0.0;
        }
        *acc += delta;
        let whole = acc.trunc();
        *acc -= whole;
        whole as i32
    };
    let wheel_x = step(&mut accumulated.0, x);
    let wheel_y = step(&mut accumulated.1, y);
    if wheel_y == 0 { -wheel_x } else { wheel_y }
}

/// Vanilla `BundleMouseActions.toggleSelectedBundleItem`: the stack's
/// selection follows `Mutable.toggleSelectedItem`, and the packet always goes,
/// naming the slot `packet_offset` on from `slot` (see [`bundle_slot_hover`]).
fn toggle_bundle_selection(
    game: &mut GameState,
    sender: &crate::net::sender::PacketSender,
    menu: i32,
    slot: u16,
    packet_offset: u16,
    selected: i32,
) {
    let current = game.selected_bundle_item(menu, slot);
    game.bundle_selection =
        (selected >= 0 && selected != current).then_some((menu, slot, selected));
    send_bundle_selection(sender, slot + packet_offset, selected);
}

/// Vanilla `BundleMouseActions.unselectedBundleItem`, if `slot` holds a bundle.
fn unselect_bundle(
    game: &mut GameState,
    sender: &crate::net::sender::PacketSender,
    menu: i32,
    slot: u16,
    packet_offset: u16,
) {
    if is_bundle_slot(game, slot) {
        toggle_bundle_selection(
            game,
            sender,
            menu,
            slot,
            packet_offset,
            crate::ui::bundle::NO_SELECTION,
        );
    }
}

fn is_bundle_slot(game: &GameState, slot: u16) -> bool {
    game.menu_slots()
        .get(usize::from(slot))
        .and_then(pomme_item::ItemStack::as_present)
        .is_some_and(crate::ui::bundle::is_bundle)
}

fn widget_keys(input: &InputState) -> WidgetKeys {
    use winit::keyboard::KeyCode as Key;
    WidgetKeys {
        tab: input.key_just_pressed(Key::Tab),
        shift: input.shift_held(),
        up: input.key_just_pressed(Key::ArrowUp),
        down: input.key_just_pressed(Key::ArrowDown),
        left: input.key_just_pressed(Key::ArrowLeft),
        right: input.key_just_pressed(Key::ArrowRight),
        select: [Key::Enter, Key::Space, Key::NumpadEnter]
            .into_iter()
            .any(|key| input.key_just_pressed(key)),
    }
}

/// `AbstractContainerScreen.mouseScrolled`: a hovered bundle with items to
/// show takes the wheel before the screen does.
fn bundle_takes_scroll(game: &GameState) -> bool {
    game.bundle_hovered
        .is_some_and(|(_, slot, _)| shown_bundle_items(game, slot) > 0)
}

/// Vanilla `BundleItem.getNumberOfItemsToShow` for the stack in `slot`.
fn shown_bundle_items(game: &GameState, slot: u16) -> usize {
    game.menu_slots()
        .get(usize::from(slot))
        .and_then(pomme_item::ItemStack::as_present)
        .and_then(crate::ui::bundle::contents)
        .map_or(0, |contents| {
            crate::ui::bundle::shown_count(contents.items.len())
        })
}

/// Vanilla `BundleMouseActions` for the slot under the cursor, after the
/// frame's clicks: leaving a bundle unselects it (`onStopHovering`), the wheel
/// steps through its contents, and its tooltip stands in for the plain one.
/// Returns whether it drew that tooltip. `packet_offset` is what the open
/// screen's own slot numbering adds to `hovered` in the selection packet;
/// `tab_names` adds the creative screen's tab lines to the tooltip; the last
/// argument is the cursor, the screen size and the GUI scale.
#[allow(clippy::too_many_arguments)]
fn bundle_slot_hover(
    elements: &mut Vec<MenuElement>,
    game: &mut GameState,
    sender: &crate::net::sender::PacketSender,
    render_assets: &crate::world::block::render_assets::BlockRenderAssets,
    menu_id: i32,
    hovered: Option<u16>,
    packet_offset: u16,
    tab_names: bool,
    scroll: (f32, f32),
    (cursor, sw, sh, gs): ((f32, f32), f32, f32, f32),
) -> bool {
    use crate::ui::bundle;
    if let Some((menu, slot, _)) = game.bundle_hovered
        && menu == menu_id
        && Some(slot) != hovered
    {
        unselect_bundle(game, sender, menu_id, slot, packet_offset);
    }
    game.bundle_hovered = hovered.map(|slot| (menu_id, slot, is_bundle_slot(game, slot)));

    let Some((_, slot, true)) = game.bundle_hovered else {
        return false;
    };
    let data = game.menu_slots()[usize::from(slot)]
        .as_present()
        .cloned()
        .expect("a bundle slot holds a stack");
    let shown = shown_bundle_items(game, slot);
    // `BundleMouseActions.onMouseScrolled`.
    // TODO: vanilla steps once per wheel event, scaled by
    // `mouseWheelSensitivity`; the input layer sums a frame's events.
    if shown > 0 && scroll != (0.0, 0.0) {
        let current = game.selected_bundle_item(menu_id, slot);
        let wheel = scroll_wheel(&mut game.bundle_scroll, scroll);
        let next = bundle::next_selection(wheel, current, shown);
        if wheel != 0 && next != current {
            toggle_bundle_selection(game, sender, menu_id, slot, packet_offset, next);
        }
    }
    let selected = game.selected_bundle_item(menu_id, slot);
    bundle::push_selected_icon(elements, &data, selected, render_assets);
    let footer = if tab_names {
        game.creative_state.tab_name_lines(&data)
    } else {
        Vec::new()
    };
    bundle::push_tooltip(elements, &data, selected, footer, (cursor, sw, sh, gs));
    true
}

fn send_bundle_selection(sender: &crate::net::sender::PacketSender, slot: u16, selected: i32) {
    sender.send(GamePacket::BundleItemSelected {
        slot: i32::from(slot),
        index: selected,
    });
}

/// Vanilla `MultiPlayerGameMode.handleCreativeModeItemAdd`: the creative
/// screen sets an inventory slot directly. Returns whether it was sent, which
/// it never is outside creative.
pub(crate) fn set_creative_slot(
    game: &mut GameState,
    connection: &ConnectionHandle,
    slot_num: u16,
    item: pomme_item::ItemStack,
) -> bool {
    if !send_creative_slot(game, connection, slot_num, item.clone()) {
        return false;
    }
    // Optimistic local update; the server echoes via ContainerSetSlot.
    game.player.inventory.set_slot(slot_num as usize, item);
    game.player.inventory.mark_slot_told(slot_num as usize);
    true
}

/// Vanilla `inventoryMenu.broadcastChanges` under the creative screen's
/// listener: every slot that changed since a creative screen was last told of
/// it goes to the server, lowest first.
fn broadcast_creative_slots(game: &mut GameState, connection: &ConnectionHandle) {
    for (slot, item) in game.player.inventory.take_changed_slots() {
        send_creative_slot(game, connection, slot, item);
    }
}

/// Vanilla `MultiPlayerGameMode.handleCreativeModeItemDrop`: the creative
/// screen drops a stack into the world through slot -1.
pub(crate) fn drop_creative_item(
    game: &mut GameState,
    connection: &ConnectionHandle,
    item: pomme_item::ItemStack,
) -> bool {
    let sent = send_creative_slot(game, connection, u16::MAX, item);
    if sent {
        game.player.drop_spam.increment();
    }
    sent
}

/// `ServerboundSetCreativeModeSlotPacket` for `slot_num`, only in creative;
/// the slot is a short on the wire, so `u16::MAX` is vanilla's -1.
fn send_creative_slot(
    game: &GameState,
    connection: &ConnectionHandle,
    slot_num: u16,
    item: pomme_item::ItemStack,
) -> bool {
    if !crate::player::is_creative(game.player.game_mode) {
        return false;
    }
    connection.packet_tx.send(GamePacket::SetCreativeModeSlot {
        slot: slot_num as i16,
        stack: item.to_wire(),
    });
    true
}

/// Predict each container click locally (instant UI + drag preview), then send
/// the predicted diff as `HashedStack`es so the server suppresses corrections
/// when the prediction is right (vanilla lockstep).
pub(crate) fn send_container_clicks(
    game: &mut GameState,
    connection: &ConnectionHandle,
    audio: &crate::audio::AudioEngine,
    ops: Vec<crate::player::click::ClickOperation>,
) {
    use crate::player::click::{ClickOperation, QuickCraftClick, QuickCraftKind, QuickCraftStatus};
    use crate::player::menu_click;

    let (container_id, state_id) = match &game.open_container {
        Some(c) => (c.id, c.state_id),
        None => (0, game.inventory_state_id),
    };

    let mut drag_kind = QuickCraftKind::Left;
    let mut drag_slots: Vec<u16> = Vec::new();
    for op in &ops {
        crafter_slot_clicked(game, connection, audio, op);
        // After the toggle, so a re-enabled crafter slot takes the click.
        let kind = game
            .open_container
            .as_ref()
            .map_or(ContainerKind::Player, |c| c.click_kind(&game.recipe_book));
        let drops = menu_click::drops_item(game.menu_slots(), &game.cursor_item, op);
        let before = game.menu_slots().to_vec();
        let carried = match op {
            ClickOperation::QuickCraft(QuickCraftClick {
                kind: qc_kind,
                status,
            }) => match status {
                QuickCraftStatus::Start => {
                    drag_kind = *qc_kind;
                    drag_slots.clear();
                    game.cursor_item.clone()
                }
                QuickCraftStatus::Add { slot } => {
                    drag_slots.push(*slot);
                    game.cursor_item.clone()
                }
                QuickCraftStatus::End => {
                    let (changed, remainder) = menu_click::drag_distribution(
                        kind,
                        game.menu_slots(),
                        &game.cursor_item,
                        &drag_kind,
                        &drag_slots,
                    );
                    for (s, item) in &changed {
                        game.set_menu_slot(*s as usize, item.clone());
                    }
                    game.cursor_item = remainder.clone();
                    remainder
                }
            },
            other => {
                let mut cursor = std::mem::take(&mut game.cursor_item);
                let mut bundle = game.bundle_click(container_id);
                let result_take = game.open_container.as_mut().and_then(|c| {
                    if c.screen == ContainerScreen::Loom {
                        return menu_click::loom_result_click(&c.slots, &mut cursor, other);
                    }
                    let trade = c.merchant.as_mut()?;
                    menu_click::merchant_result_click(trade, &c.slots, &mut cursor, other)
                });
                let changed = result_take.unwrap_or_else(|| {
                    menu_click::apply_click(
                        kind,
                        game.menu_slots(),
                        &mut cursor,
                        other,
                        crate::player::is_creative(game.player.game_mode),
                        &mut bundle,
                    )
                });
                game.finish_bundle_click(container_id, bundle, audio);
                game.cursor_item = cursor;
                for (s, item) in &changed {
                    game.set_menu_slot(*s as usize, item.clone());
                }
                game.cursor_item.clone()
            }
        };
        // `MultiPlayerGameMode.handleContainerInput` diffs every slot after
        // the click, so the slots a slot's listeners set (the stonecutter's
        // and loom's results) go out too.
        // TODO: the anvil and grindstone results, which their `slotsChanged`
        // sets on the client too.
        let changed = menu_click::changed_slots(&before, game.menu_slots());

        // Vanilla runs the click locally, where the drop swings, before
        // sending it.
        // TODO: as for the other drops, only the packet; the arm doesn't move.
        if drops {
            send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
        }
        let hashed = |item| crate::net::item_codec::hashed_stack(item, &game.registries);
        connection
            .packet_tx
            .send(GamePacket::ContainerClick(ContainerClick {
                container_id,
                state_id: state_id as i32,
                slot: op.slot_num().map(|s| s as i16).unwrap_or(-999),
                button: op.button_num() as i8,
                input: op.input(),
                changed_slots: menu_click::in_sent_order(changed)
                    .iter()
                    .map(|(s, item)| (*s as i16, hashed(item)))
                    .collect(),
                carried: hashed(&carried),
            }));
    }
}

/// Vanilla `CrafterScreen.slotClicked`, run before the click itself: a pickup
/// on an empty grid slot enables it when disabled or, with nothing carried,
/// disables it; a number-key swap of a held item into a disabled slot enables
/// it. The new state is set locally and sent, with a click sound.
fn crafter_slot_clicked(
    game: &mut GameState,
    connection: &ConnectionHandle,
    audio: &crate::audio::AudioEngine,
    op: &crate::player::click::ClickOperation,
) {
    use crate::player::click::{ClickOperation, PickupClick};
    use crate::ui::crafter::{GRID_SLOTS, slot_disabled};

    let Some(c) = &mut game.open_container else {
        return;
    };
    if c.screen != ContainerScreen::Crafter || crate::player::is_spectator(game.player.game_mode) {
        return;
    }
    let (slot, enable) = match op {
        ClickOperation::Pickup(
            PickupClick::Left { slot: Some(s) } | PickupClick::Right { slot: Some(s) },
        ) => {
            let s = usize::from(*s);
            if s >= GRID_SLOTS || !c.slots[s].is_empty() {
                return;
            }
            if slot_disabled(&c.data, s) {
                (s, true)
            } else if game.cursor_item.is_empty() {
                (s, false)
            } else {
                return;
            }
        }
        ClickOperation::Swap(swap) => {
            let s = usize::from(swap.source_slot);
            if s >= GRID_SLOTS || !c.slots[s].is_empty() || !slot_disabled(&c.data, s) {
                return;
            }
            // The player inventory is indexed like the player menu.
            let Some(held) = ContainerKind::Player.swap_target_slot(swap.target_slot) else {
                return;
            };
            if game.player.inventory.slot(held.into()).is_empty() {
                return;
            }
            (s, true)
        }
        _ => return,
    };
    // `CrafterMenu.setSlotState`, then `handleSlotStateChanged`.
    c.data[slot] = if enable { 0 } else { 1 };
    connection
        .packet_tx
        .send(GamePacket::ContainerSlotStateChanged {
            slot: slot as i32,
            container_id: c.id,
            new_state: enable,
        });
    audio.play_player_sound(
        "ui.button.click",
        game.player.position,
        0.4,
        if enable { 1.0 } else { 0.75 },
    );
}

fn sleeping_head_pitch_deg(is_sleeping: bool, head_x_rot_deg: f32) -> f32 {
    if is_sleeping { 0.0 } else { head_x_rot_deg }
}

/// What a shader pack reads about the player's surroundings (Iris's
/// `BiomeUniforms` and `blindness`).
fn pack_world(game: &mut GameState) -> PackWorld {
    use crate::renderer::pipelines::weather::{Precip, precipitation_for};
    let registry = crate::net::connection::biome_registry(&game.registries);
    if registry.is_some_and(|r| r.map.len() != game.pack_biome_names.len()) {
        game.pack_biome_names = registry
            .into_iter()
            .flat_map(|r| r.map.keys())
            .map(ToString::to_string)
            .collect();
    }
    // Iris reads them at `blockPosition()`, the feet.
    let feet = game.player.position;
    let [x, y, z] = [feet.x, feet.y, feet.z].map(|c| c.floor() as i32);
    let biome = game.chunk_store.biome_id(x, y, z);
    let climate = game.biome_climate.get(&biome).copied().unwrap_or_default();
    // Iris: a second of fade-out at the end, full while infinite.
    let blindness = game.player.effects.duration("blindness").map_or(0.0, |d| {
        if d < 0 {
            1.0
        } else {
            (d as f32 / 20.0).clamp(0.0, 1.0)
        }
    });
    PackWorld {
        biome: biome as i32,
        biome_names: Arc::clone(&game.pack_biome_names),
        precipitation: match precipitation_for(&climate, y) {
            Precip::None => 0,
            Precip::Rain => 1,
            Precip::Snow => 2,
        },
        temperature: climate.temperature,
        rainfall: climate.downfall,
        blindness,
    }
}

/// Vanilla `GameRenderer.renderItemInHand`: not while asleep, with the HUD
/// hidden (F1), or in spectator.
pub(crate) fn renders_first_person_hand(game: &GameState) -> bool {
    hand_visible(
        game.player.is_sleeping(),
        game.hide_gui,
        game.player.game_mode,
    )
}

/// Vanilla `LevelExtractor.extractBlockOutline` under
/// `GameRenderer.shouldRenderBlockOutline`: the targeted block's outline
/// shape and its origin, unless the HUD is hidden or the player can't build
/// there.
fn block_outline(
    game: &GameState,
    selected_slot: u8,
) -> Option<(
    glam::DVec3,
    &'static [crate::physics::block_shape::LocalBox],
)> {
    let Some(HitResult::Block(hit)) = camera_target(game) else {
        return None;
    };
    if game.hide_gui {
        return None;
    }
    let pos = hit.block_pos;
    let block_state_data = block_state_data_at(game, pos);
    if !game.world_border.contains_block(pos) {
        return None;
    }
    if block_state_data.is_air() {
        return None;
    }
    // TODO: gate on `abilities.mayBuild` rather than the game mode once it's
    // tracked.
    match game.player.game_mode {
        3 if !crate::player::interaction::interactable_in_spectator(block_state_data) => {
            return None;
        }
        // TODO: shown while the held item's `can_break` or `can_place_on`
        // matches the block.
        2 => return None,
        _ => {}
    }
    let held_item = game.player.inventory.hand_stacks(selected_slot)[0]
        .map(|data| crate::player::inventory::item_resource_name(data.kind));
    let boxes = crate::physics::block_shape::outline_shape_holding_data(
        block_state_data,
        held_item.as_deref(),
    );
    Some((
        block_state_data.outline_shape_position(pos.x, pos.y, pos.z),
        boxes,
    ))
}

/// A rider's place, from [`GameState::seat`].
struct Seat {
    feet: glam::DVec3,
    boat: Option<BoatSeat>,
}

/// How a boat holds its rider: the body yaw it gives it and the turn it
/// passes on this tick.
struct BoatSeat {
    body: f32,
    delta_rotation: f32,
}

/// Vanilla `AbstractBoat.clampRotation` for a passenger that isn't a mob:
/// `yaw` held within 105 degrees of the boat's `body` yaw.
pub(crate) fn clamp_rider_yaw(yaw: f32, body: f32) -> f32 {
    let delta = crate::entity::wrap_degrees(yaw - body);
    yaw + delta.clamp(-105.0, 105.0) - delta
}

/// Vanilla `Minecraft.hitResult`.
// TODO: pick from a spectated entity; the target is cast from the player's
// own body, so nothing counts as targeted while spectating one.
fn camera_target(game: &GameState) -> Option<HitResult> {
    game.camera_entity
        .is_none()
        .then_some(game.interaction.target)?
}

fn block_state_data_at(
    game: &GameState,
    pos: crate::position::BlockPos,
) -> &crate::world::block::BlockStateData {
    game.block_registry
        .block_state_data(game.chunk_store.get_block_state(pos.x, pos.y, pos.z))
}

/// Vanilla `Hud.canRenderCrosshairForSpectator`: the target is a block shown
/// as interactable in spectator mode, or a menu-providing entity.
fn spectator_crosshair(game: &GameState) -> bool {
    match camera_target(game) {
        Some(HitResult::Block(hit)) => crate::player::interaction::interactable_in_spectator(
            block_state_data_at(game, hit.block_pos),
        ),
        // `MenuProvider`: the `ContainerEntity`s.
        Some(HitResult::Entity(hit)) => game
            .entity_kinds
            .get(&hit.entity_id)
            .is_some_and(|&kind| is_container_entity(kind)),
        _ => false,
    }
}

fn hand_visible(sleeping: bool, hide_gui: bool, game_mode: u8) -> bool {
    !sleeping && !hide_gui && game_mode != 3
}

fn should_render_local_player(
    benchmark_running: bool,
    first_person: bool,
    sleeping: bool,
    death_animation_finished: bool,
) -> bool {
    !benchmark_running && (!first_person || sleeping) && !death_animation_finished
}

fn eye_lightmap_brightness(game: &GameState) -> f32 {
    let eye = game.player.eye_pos();
    let level = game.chunk_store.max_local_raw_brightness(
        eye.x.floor() as i32,
        eye.y.floor() as i32,
        eye.z.floor() as i32,
        game.sky_darken(),
    );
    crate::world::light::lightmap_brightness(level, game.ambient_light)
}

/// Approximates vanilla's data-driven `equippable.camera_overlay` component
/// check (item components aren't tracked): a carved pumpkin in the head slot.
fn head_is_carved_pumpkin(player: &LocalPlayer) -> bool {
    match player.inventory.slot(crate::player::inventory::ARMOR_START) {
        pomme_item::ItemStack::Present(d) => {
            crate::player::inventory::item_resource_name(d.kind) == "carved_pumpkin"
        }
        _ => false,
    }
}

/// Vanilla `Camera.setup`: the third-person camera backs off by the larger of
/// the player's and a living mount's `camera_distance`.
fn detached_distance(own: f32, mount: Option<f32>) -> f32 {
    mount.map_or(own, |mount| own.max(mount))
}

/// `Camera.alignWithEntity` for a rider of a `Minecart` under the new
/// behaviour: the eye is carried by the cart's lerped position rather than
/// by the player's own.
fn riding_cart_eye(game: &GameState, partial_tick: f32) -> Option<Position> {
    let cart = game.non_living_store.get(game.riding_vehicle_id?)?;
    let lerp = cart.minecart.lerp.as_ref().filter(|lerp| lerp.has_lerp())?;
    (cart.kind == EntityKind::Minecart).then(|| {
        let player = &game.player;
        let eye_height =
            player.prev_eye_height + (player.eye_height - player.prev_eye_height) * partial_tick;
        Position::from(
            lerp.at(partial_tick).position
                + (*player.position - *cart.position)
                + glam::dvec3(0.0, f64::from(eye_height), 0.0),
        )
    })
}

/// Vanilla `LivingEntity.getBedOrientation` for a sleeper's bed.
fn bed_orientation(
    game: &GameState,
    sleeping_pos: Option<crate::position::BlockPos>,
) -> Option<BedDirection> {
    block_state_data_at(game, sleeping_pos?).bed_direction()
}

/// Vanilla `LivingEntityRenderer`: hurt or dying entities take the red overlay.
fn has_red_overlay(hurt_time: u8, death_time: u32) -> bool {
    hurt_time > 0 || death_time > 0
}

/// Vanilla `LivingEntityRenderState.deathTime`: the clock plus the partial
/// tick, or zero while alive.
fn render_death_time(death_time: u32, partial_tick: f32) -> f32 {
    if death_time > 0 {
        death_time as f32 + partial_tick
    } else {
        0.0
    }
}

/// The beacons' beams, which show from the whole render distance whether or
/// not the beacon itself is in view (`BeaconRenderer.shouldRender`).
fn push_beacon_beams(
    quads: &mut Vec<CustomQuad>,
    game: &GameState,
    camera: glam::DVec3,
    anchor: glam::DVec3,
    render_distance: u32,
    partial_tick: f32,
) {
    let view_distance = f64::from(render_distance * 16);
    let animation_time = beacon_beam::animation_time(game.sky_state.game_time, partial_tick);
    for (pos, be) in game.chunk_store.block_entities.near(camera, view_distance) {
        let Some(beacon) = &be.beacon else {
            continue;
        };
        let distance = (camera - pos.center()).xz().length();
        if distance >= view_distance {
            continue;
        }
        beacon_beam::push_beacon(
            quads,
            beacon.beam(),
            (pos.corner() - anchor).as_vec3(),
            distance as f32,
            animation_time,
            game.interaction.is_scoping(),
        );
    }
}

/// `SkullBlock.getTicker`: the dragon and piglin heads animate while powered.
fn tick_skulls(game: &mut GameState) {
    let store = &mut game.chunk_store;
    for pos in store.block_entities.positions(BlockEntityKind::Skull) {
        let state = store.get_block_state(pos.x, pos.y, pos.z);
        let data = game.block_registry.block_state_data(state);
        let block = crate::world::block_entity::SkullBlock::of(data.id(), data.properties());
        let entity = store.block_entities.get_mut(&pos);
        if let Some(block) = block.filter(|block| block.is_animated())
            && let Some(skull) = entity.and_then(|entity| entity.skull.as_mut())
        {
            skull.tick(block.powered);
        }
    }
}

/// Vanilla `Hud.tick`: the held-item tooltip timer resets to 40 when the
/// selected item's type or hover name changes, clears when the slot empties,
/// and otherwise counts down.
fn tick_tool_highlight(core: &AppCore, game: &mut GameState) {
    use pomme_item::ItemStack;
    let selected = game
        .player
        .inventory
        .hotbar_slots()
        .get(core.input.selected_slot() as usize)
        .cloned()
        .unwrap_or(ItemStack::Empty);
    match (&selected, &game.last_tool_highlight) {
        (ItemStack::Empty, _) => game.tool_highlight_timer = 0,
        (ItemStack::Present(new), ItemStack::Present(old))
            if new.kind == old.kind
                && crate::ui::common::item_display_name(new)
                    == crate::ui::common::item_display_name(old) =>
        {
            game.tool_highlight_timer = game.tool_highlight_timer.saturating_sub(1);
        }
        _ => game.tool_highlight_timer = 40,
    }
    game.last_tool_highlight = selected;
}

/// Vanilla `DeltaTracker.Timer.advanceGameTime` and `runTick`'s
/// `min(10, ticksToDo)`: every whole tick owed leaves the accumulator and at
/// most ten run.
pub(super) fn ticks_to_run(accumulator: &mut f32) -> u32 {
    let mut owed = 0;
    while *accumulator >= TICK_RATE {
        *accumulator -= TICK_RATE;
        owed += 1;
    }
    owed.min(10)
}

/// Runs a frame's client ticks, between vanilla `Minecraft.runTick`'s packet
/// processing and its `level.update()`.
fn run_ticks(
    core: &mut AppCore,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
    ticks: u32,
) {
    // Vanilla `Minecraft.runTick` ticks textures once per frame that runs any
    // ticks, before them.
    // TODO: vanilla also skips this while singleplayer is paused and under
    // `/tick freeze` (`isLevelRunningNormally`); pomme tracks neither yet.
    if ticks == 0 {
        return;
    }
    if game.deterministic {
        gfx.renderer.hold_texture_animations();
    } else {
        gfx.renderer.tick_texture_animations();
    }
    for _ in 0..ticks {
        game.tick_count = game.tick_count.wrapping_add(1);
        // `Minecraft.tick`: first, unless a singleplayer game is paused.
        if !(game.singleplayer && game.paused) {
            game.tick_rate.tick();
        }
        if !game.deterministic {
            game.block_light_flicker = tick_block_light_flicker(game.block_light_flicker);
        }
        // Vanilla `Minecraft.tick` order: `gameMode.tick` drives the connection
        // tick (and so the level load tracker) before the level's entities,
        // i.e. before the local player moves or sends anything.
        AppCore::tick_level_load(gfx.renderer.camera_render_position(), connection, game);
        // Vanilla Gui.tick falls back from dead health alone when no screen is
        // open, so death UI/auto-respawn must not depend on PlayerCombatKill.
        let has_screen = game.full_screen_open()
            || game.paused
            || game.options_from_game
            || game.gui_open()
            || game.chat.is_open();
        if game.dead && !has_screen {
            match crate::app::core::death_route(game.show_death_screen) {
                crate::app::core::DeathRoute::ShowDeathScreen => {
                    core.open_death_screen(connection, &gfx.window, game, None);
                }
                crate::app::core::DeathRoute::Respawn => core.send_respawn(connection, game),
            }
        }
        let local_player_was_removed = game.dead && game.player.death_animation_finished();
        core.tick_physics(&mut gfx.renderer, connection, game);
        // `LocalPlayer.tick` returns before `super.tick()` until the client has
        // loaded, so the player's own baseTick state waits with it.
        if game.client_loaded && !local_player_was_removed {
            // LivingEntity.baseTick hurt/effects and Player.tick sleep state
            // still run on the tick-20 removal tick, then stop with future
            // entity ticks.
            game.player.tick_hurt();
            game.player.effects.tick();
            game.player.tick_sleep();
        }
        game.item_entity_store
            .tick(&game.chunk_store, game.block_registry.block_state_table());
        game.drop_non_living_rider_motion();
        let discarded = tick_non_living(game, core.user.uuid);
        core.remove_entities(&mut gfx.renderer, game, &discarded);
        game.position_non_living_riders();
        let camera_pos = gfx.renderer.camera_render_position();
        // The particles entities add during `tickEntities`.
        for particle in game.non_living_store.take_particles() {
            game.particle_store.add_server_particle(
                particle.kind,
                false,
                particle.pos,
                particle.velocity,
                camera_pos,
            );
        }
        // `LightningBolt.tick`'s sounds and `setSkyFlashTime(2)`.
        for (id, at) in game.non_living_store.take_strikes() {
            if game.silent_entities.contains(&id) {
                continue;
            }
            for (event, volume, pitch) in [
                ("entity.lightning_bolt.thunder", 10000.0, 0.8),
                ("entity.lightning_bolt.impact", 2.0, 0.5),
            ] {
                core.audio.play_world_sound(
                    &SoundRef::event(event),
                    CATEGORY_WEATHER,
                    at,
                    volume,
                    pitch + fastrand::f32() * 0.2,
                    fastrand::u64(..),
                );
            }
        }
        if game.non_living_store.take_sky_flash() {
            game.sky_flash_time = SKY_FLASH_TIME;
        }
        // `Level.tickBlockEntities`, which ends `tickEntities`.
        crate::world::conduit::tick_conduits(
            &mut game.chunk_store,
            game.block_registry.block_state_table(),
            &game.entity_store,
            &mut game.particle_store,
            game.sky_state.game_time as i64,
            camera_pos,
        );
        // `ClientLevel.tick`'s explosion tracker, after the entities.
        game.particle_store.tick_explosions(
            &game.chunk_store,
            game.block_registry.block_state_table(),
            camera_pos,
        );
        if !game.deterministic {
            game.level_runtime.animate_tick(
                &game.block_registry,
                &game.chunk_store,
                &mut game.particle_store,
                *game.player.position,
                camera_pos,
            );
        }
        game.particle_store
            .tick(&game.chunk_store, game.block_registry.block_state_table());
        game.block_entity_anim.tick();
        game.chunk_store.block_entities.tick_client();
        BlockEntities::tick_beacons(
            &mut game.chunk_store,
            game.block_registry.block_state_table(),
            game.block_registry.tags(),
            game.sky_state.game_time,
        );
        tick_skulls(game);
        tick_spawners(game, gfx.renderer.camera_render_position());
        crate::app::core::tick_moving_pistons(game);
        crate::app::core::play_movement_sounds(&core.audio, game);
        core.audio.tick_in_game();
        crate::app::core::tick_elytra_winds(&core.audio, game);
        crate::app::core::tick_minecart_sounds(&core.audio, game);
        game.title.tick();
        tick_tool_highlight(core, game);
        // LocalPlayer.handlePortalTransitionEffect belongs to aiStep, which is
        // skipped once tickDeath removes the player at exactly death tick 20.
        let local_player_ai_step_ran = !game.dead || !game.player.death_animation_finished();
        let inside_portal = game
            .player
            .is_inside_nether_portal(&game.chunk_store, game.block_registry.block_state_table());
        if local_player_ai_step_ran && game.player.tick_portal_effect(inside_portal) {
            // Vanilla forLocalAmbience: AMBIENT category at the listener,
            // volume 0.25, pitch 0.8..1.2.
            core.audio.play_world_sound(
                &SoundRef::event("block.portal.trigger"),
                CATEGORY_AMBIENT,
                game.player.position,
                0.25,
                fastrand::f32() * 0.4 + 0.8,
                fastrand::u64(..),
            );
        }
        // Vanilla Hud.updateVignetteBrightness: 1%-per-tick smoothing toward
        // the darkness of the eye block's light level; the harness's
        // deterministic step sets it outright, so shots don't depend on time
        // in game.
        let target = (1.0 - eye_lightmap_brightness(game)).clamp(0.0, 1.0);
        let rate = if game.deterministic { 1.0 } else { 0.01 };
        game.vignette_brightness += (target - game.vignette_brightness) * rate;
        // Vanilla `Hud.tickAutosaveIndicator`.
        game.last_saving_indicator_value = game.saving_indicator_value;
        let target = if gfx.renderer.screenshot_saving() {
            1.0
        } else {
            0.0
        };
        game.saving_indicator_value = game.saving_indicator_value.lerp(target, 0.2);
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.enchant
        {
            state.tick(&c.slots, &c.data);
            // Vanilla `EnchantmentScreen.containerTick` keeps the XP bar
            // prioritized while the screen is open.
            game.xp_display_start_tick = game.tick_count as i64;
        }
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.smithing
        {
            state.tick(&c.slots);
        }
        AppCore::send_client_tick_end(connection);
    }
    gfx.renderer.tick_lightmap(lightmap_info(
        game,
        core.menu.options.brightness,
        sky_partial_tick(core),
    ));
}

pub fn update_game(
    core: &mut AppCore,
    dt: f32,
    raw_dt: f32,
    gfx: &mut Gfx,
    connection: &ConnectionHandle,
    game: &mut GameState,
) -> GameUpdateResult {
    // Snapshot last frame's phase timings before this frame overwrites them:
    // they align with `raw_dt`, which measures the previous frame's full
    // duration.
    let frame_start = std::time::Instant::now();
    let prev_phases = game.last_update_phases;

    // Position the audio listener at the player's head and push current
    // volumes before draining sound packets this frame.
    let listener_pos = game.player.eye_pos();
    core.audio.set_listener(
        listener_pos,
        game.player.look_dir.y_rot_deg(),
        game.player.look_dir.x_rot_deg(),
    );
    core.audio
        .update_entity_sound_position(game.player.entity_id, game.player.position);
    core.audio.set_volumes(core.menu.category_volumes());
    core.audio
        .set_subtitles_enabled(core.menu.options.show_subtitles);

    gfx.renderer.set_vsync(core.vsync());
    gfx.renderer
        .set_menu_blur_radius(core.menu.options.menu_background_blurriness);
    gfx.renderer.set_chunk_fade_ms(core.menu.chunk_fade_ms());
    game.chat.set_options(core.menu.options.chat_options);

    // Vanilla pauseIfInactive: losing OS focus for more than half a second
    // with no screen open pauses the game, which also releases the cursor
    // (otherwise a system overlay like Win-key search opens over a still
    // captured cursor). TODO: F3+P toggle (options.pauseOnLostFocus).
    if core.pause_on_lost_focus
        && core
            .unfocused_since
            .is_some_and(|t| t.elapsed().as_millis() > 500)
        && game.input_live()
        && !game.dead
    {
        game.paused = true;
        game.pause_screen = PauseScreen::Main;
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    // A harness press goes through the debug chords as a key event's press
    // does, then releases.
    #[cfg(feature = "test-harness")]
    if let Some(code) = core.input.take_harness_release() {
        let f3_held = core.input.action_held(Action::DebugModifier);
        if game.handle_debug_key(
            code,
            f3_held,
            &core.input.key_bindings,
            &mut core.menu,
            connection,
        ) {
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        game.on_key_released(code, &core.input, connection);
    }
    #[cfg(feature = "test-harness")]
    if let Some(code) = core.input.take_harness_key_up() {
        game.on_key_released(code, &core.input, connection);
    }

    // The ticks the loading screen handed over finish before any packet is
    // handled, as vanilla's join tick does.
    let carried = std::mem::take(&mut core.carried_ticks);
    run_ticks(core, gfx, connection, game, carried);

    // Added before the drain, which takes every packet when a tick is owed.
    core.tick_accumulator += dt;
    let disconnect_reason =
        core.drain_network_events(connection, None, &mut gfx.renderer, &gfx.window, game);
    crate::ui::menu::sync_resource_packs(core);
    if let Some(reason) = disconnect_reason {
        return GameUpdateResult::Disconnected { reason };
    }

    game.chat.tick();
    for mark in game.chat.take_chat_marks() {
        connection.packet_tx.mark_chat(mark);
    }

    game.drain_and_upload_meshes(&mut gfx.renderer);

    game.hide_lightning_flashes = core.menu.options.hide_lightning_flashes;
    // Sky time ticks unconditionally so it keeps flowing in menus.
    core.time_tick_accumulator = (core.time_tick_accumulator + dt).min(1.0);
    while core.time_tick_accumulator >= TICK_RATE {
        // `ClientLevel.tick` moves the border before the time.
        game.world_border.tick();
        game.sky_state.game_time = game.sky_state.game_time.wrapping_add(1);
        game.clocks.tick(game.sky_state.game_time);
        game.sync_day_time();
        game.sample_biomes(gfx.renderer.camera_render_position());
        // `EnvironmentAttributeProbe` reads the level after its tick.
        game.sky_flash_time = (game.sky_flash_time - 1).max(0);
        game.environment_probe.tick(game.resolve_environment());
        core.time_tick_accumulator -= TICK_RATE;
    }

    if game.input_live() && game.chunk_load_bench.is_none() {
        let scoping = game.interaction.is_scoping_view(&gfx.renderer);
        gfx.renderer.update_camera(
            &mut core.input,
            dt,
            core.menu.options.sensitivity,
            core.menu.options.invert_mouse_x,
            core.menu.options.invert_mouse_y,
            scoping,
        );
        // `Entity.turn` tells the vehicle (`onPassengerTurned`): a boat holds
        // its rider's yaw within reach of its own.
        if let Some(boat) = game
            .riding_vehicle()
            .filter(|v| crate::entity::is_boat(v.entity_type))
        {
            let look = gfx.renderer.camera_look_dir();
            let yaw = clamp_rider_yaw(look.y_rot_deg(), boat.body_y_rot_deg);
            gfx.renderer
                .set_camera_look_dir(LookDirection::new(yaw, look.x_rot_deg()));
        }
    }

    // Menus never pause the simulation; tick_physics substitutes neutral input.
    let ticks = ticks_to_run(&mut core.tick_accumulator);
    run_ticks(core, gfx, connection, game, ticks);

    // Once per frame after the frame's ticks, where vanilla `Minecraft.runTick`
    // calls `level.update()`.
    game.update_light();

    // F1 (vanilla keyToggleGui); only while no screen or chat is open.
    if core.input.action_input_just_pressed(Action::ToggleGui) && game.input_live() {
        game.hide_gui = !game.hide_gui;
    }
    if std::mem::take(&mut game.stop_sleeping_requested) {
        core.send_stop_sleeping(connection, game);
    }

    // Vanilla `Gui.tick`: the bed chat follows the sleeping state.
    if !game.player.is_sleeping() && game.chat.on_player_woke_up(game.command_tree.as_deref()) {
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    if game.player.is_sleeping() && game.input_live() {
        game.chat.open_in_bed(game.command_tree.as_deref());
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    // TODO: remaining vanilla keybinds with no backing feature yet:
    // L advancements, P social interactions, O friends overlay (in-game),
    // G quick actions, C/X creative saved hotbars, spectator hotbar select.

    announce_screenshots(gfx, game);

    // F3+A: drop every mesh and re-enqueue all loaded columns.
    if game.pending_chunk_reload {
        game.pending_chunk_reload = false;
        game.remesh_all_columns();
        gfx.renderer.clear_chunk_meshes();
        game.vis_valid = false;
        game.pending_load_rescan = true;
    }

    let partial_tick = core.tick_accumulator / TICK_RATE;

    let enter = core.input.enter_pressed();
    let tab = core.input.tab_pressed();
    let shift = core.input.shift_held();
    let up = core.input.up_pressed();
    let down = core.input.down_pressed();
    let page_up = core.input.page_up_pressed();
    let page_down = core.input.page_down_pressed();
    // The ordered key/char stream goes to whichever text consumer owns this
    // frame; menus (in-game options) drain it themselves in build_menu_input.
    let text_events = if game.chat.is_open() || game.wants_text_input() {
        core.input.drain_text_events()
    } else {
        Vec::new()
    };
    let text_sw = gfx.renderer.screen_width() as f32;
    let text_gs = core
        .menu
        .gui_scale(text_sw, gfx.renderer.screen_height() as f32);
    let text_fs = common::FONT_SIZE * text_gs;
    let chat_was_open = game.chat.is_open();
    if game.dialog_open() {
        // The dialog, or the ConfirmScreen over it, replaces ChatScreen and
        // takes its input; `build_server_screens` hands the typing on.
    } else if let Some(msg) = game.chat.handle_key_input(
        &text_events,
        enter,
        tab,
        shift,
        up,
        down,
        page_up,
        page_down,
        text_sw - 4.0 * text_gs,
        &|s| gfx.renderer.menu_text_width(s, text_fs),
        game.command_tree.as_deref(),
    ) {
        core.send_chat_message(connection, msg);
    }
    // Enter closes chat even when there was nothing to send.
    if chat_was_open && !game.chat.is_open() {
        core.apply_cursor_grab(&gfx.window, Some(game));
    }
    if game.server_dialog.is_none() && game.chat.is_open() {
        let scroll = core.input.consume_menu_scroll();
        if scroll != 0.0 {
            game.chat
                .handle_scroll(core.input.cursor_pos(), scroll, shift);
        }
    }
    if let Some((id, command)) = game.chat.take_suggestion_request() {
        connection.packet_tx.send(GamePacket::CommandSuggestion {
            id: id as i32,
            command,
        });
    }

    // Chat counts as text capture too, so digits/E/Q/F type instead of acting
    // as game keys (vanilla suppresses KeyMappings while any screen is open).
    core.input.text_capture = game.wants_text_input() || game.chat.is_open();
    let screen_open = game.paused || game.gui_open() || game.full_screen_open();
    core.input.set_menu_capture(screen_open);
    core.input.controls = core.menu.options.controls;
    core.input
        .set_screen_open(screen_open || core.input.text_capture);
    game.player.sprint_window = u32::from(core.menu.options.controls.sprint_window);
    core.input.spectator = crate::player::is_spectator(game.player.game_mode);
    let faces_shown = (core.input.spectator && game.spectator.is_menu_active())
        || (game.online_mode && core.input.performing_action(input::Action::ViewPlayerList));
    core.sync_game_dynamic_atlas(game, &mut gfx.renderer, faces_shown);

    // The F3+F4 switcher shows the mouse cursor while open.
    let switcher_open = game.game_mode_switcher.is_some();
    if switcher_open != game.switcher_was_open {
        game.switcher_was_open = switcher_open;
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    let mut close_inventory = false;
    let mut pause_action = PauseAction::None;
    let mut death_action = DeathAction::None;

    let sleeping_direction = bed_orientation(game, game.player.sleeping_pos);
    let is_sleeping = game.player.is_sleeping();
    // `Camera.alignWithEntity`, then the first-person sleeping `move(0, 0.15,
    // 0)`.
    let first_person_lift = if is_sleeping && gfx.renderer.is_first_person() {
        0.15
    } else {
        0.0
    };
    // Vanilla `Camera.setup` follows the camera entity: a spectated mob's
    // eye and view rotation, else the local player's.
    let spectated = game.spectated();
    let camera_pivot = match spectated {
        Some(e) => e.eye_position(partial_tick),
        None => {
            riding_cart_eye(game, partial_tick).unwrap_or_else(|| {
                game.player
                    .prev_eye_pos()
                    .lerp(game.player.eye_pos(), partial_tick as f64)
            }) + glam::dvec3(0.0, first_person_lift, 0.0)
        }
    };
    gfx.renderer.sync_camera_pos(camera_pivot);
    gfx.renderer
        .set_camera_yaw_ease(game.rider_yaw_turn * (1.0 - partial_tick));
    gfx.renderer
        .set_entity_camera_look(spectated.map(|e| e.view_look(partial_tick)));
    gfx.renderer.set_sleeping_camera_look(is_sleeping.then(|| {
        sleeping_direction
            .map(BedDirection::camera_yaw_deg)
            .unwrap_or(0.0)
    }));
    // Per-frame FOV interpolation; set before the frustum/view-projection
    // reads.
    gfx.renderer.set_render_partial_tick(partial_tick);
    gfx.renderer.set_death_time(if game.dead {
        game.player.death_time as f32 + partial_tick
    } else {
        0.0
    });
    gfx.renderer.set_hurt(
        game.player.hurt_time,
        game.player.hurt_dir,
        core.menu.options.damage_tilt_strength,
    );
    // Plain lerp (vanilla getInterpolatedWalkDistance); the
    // forward-extrapolating camera variant judders across tick boundaries when
    // per-tick speed varies.
    let bob_walk = game
        .player
        .prev_walk_dist
        .lerp(game.player.walk_dist, partial_tick);
    let bob_amount = game.player.prev_bob.lerp(game.player.bob, partial_tick);
    gfx.renderer.set_view_bob(
        bob_walk,
        bob_amount,
        core.menu.options.view_bobbing && !game.deterministic,
    );
    gfx.renderer.set_post_effect(game.drawn_spectator_effect());
    gfx.renderer.update_third_person_distance(
        game.block_registry.render_view(),
        camera_pivot,
        &game.chunk_store,
        game.third_person_distance(),
    );
    // Esc cancels a running benchmark.
    if std::mem::take(&mut game.chunk_load_abort) && game.chunk_load_bench.take().is_some() {
        end_chunk_load(core, game, connection);
    }
    // Watch the chunk-load benchmark from straight above, framed to its load
    // radius.
    match &game.chunk_load_bench {
        Some(bench) => {
            let radius = bench.effective_rd().max(1) as f32 * 16.0;
            gfx.renderer.set_top_down_radius(radius);
        }
        None => gfx.renderer.clear_top_down(),
    }

    let sw = gfx.renderer.screen_width() as f32;
    let sh = gfx.renderer.screen_height() as f32;
    let gs = core.menu.gui_scale(sw, sh);

    let mut elements: Vec<MenuElement> = Vec::new();

    // A player head resolves its profile when its item draws: on the HUD's
    // hotbar and offhand, and in the open screen's slots and cursor.
    let inventory = &game.player.inventory;
    let screen_slots =
        game.inventory_open || game.open_container.is_some() || game.creative_inventory_open;
    let shown = if screen_slots {
        game.menu_slots()
    } else {
        inventory.hotbar_slots()
    };
    for profile in shown
        .iter()
        .chain([inventory.offhand(), &game.cursor_item])
        .filter_map(pomme_item::ItemStack::as_present)
        .filter_map(crate::ui::common::HeadProfile::of_stack)
    {
        core.request_head(&profile);
    }

    // TODO: Pomme doesn't track the server's reduced debug info yet.
    let enabled = core
        .menu
        .debug_entries
        .currently_enabled(game.show_debug, false);
    let mut debug = if enabled.is_empty() {
        DebugColumns::default()
    } else {
        debug_entries::entry_columns(
            &enabled,
            &DebugEntryInput {
                fps: gfx.fps_counter.display_fps(),
                framerate_limit: core.menu.options.max_framerate,
                present_mode: gfx.renderer.present_mode(),
                refresh_rate_hz: gfx
                    .window
                    .current_monitor()
                    .and_then(|monitor| monitor.refresh_rate_millihertz())
                    .map(|millihertz| millihertz as f32 / 1000.0),
                lows: gfx.fps_counter.lows(),
            },
        )
    };
    if game.show_debug {
        let info = hud::DebugInfo {
            debug_options_key: hud::format_debug_keybind(
                &core.input.key_bindings,
                Action::DebugDebugOptions,
            ),
            position: *game.player.position,
            y_rot_deg: gfx.renderer.camera_look_dir().y_rot_deg(),
            x_rot_deg: gfx.renderer.camera_look_dir().x_rot_deg(),
            target_block: game.interaction.target.and_then(|t| {
                let HitResult::Block(t) = t else {
                    return None;
                };
                let state =
                    game.chunk_store
                        .get_block_state(t.block_pos.x, t.block_pos.y, t.block_pos.z);
                let block_state_data = game.block_registry.block_state_data(state);
                let props = block_state_data
                    .properties()
                    .entries()
                    .map(|(k, v)| format!("{k}: {v}"))
                    .collect();
                Some((
                    t.block_pos,
                    t.face,
                    block_state_data.id().to_string(),
                    props,
                ))
            }),
            chunk_count: gfx.renderer.loaded_chunk_count(),
            sections_drawn: gfx.renderer.sections_drawn(),
            triangles_drawn: gfx.renderer.last_timings().triangles,
            occlusion_on: game.chunk_occlusion_enabled,
            // The middle slot is unused.
            mesh_gate: game
                .vis_valid
                .then_some((game.mesh_gate.visible, 0, game.mesh_gate.hidden)),
            gpu_name: gfx.renderer.gpu_name(),
            vulkan_version: gfx.renderer.api_version(),
            screen_w: gfx.renderer.screen_width(),
            screen_h: gfx.renderer.screen_height(),
            timings: Some(hud::FrameTimings {
                gpu: gfx.renderer.last_timings().gpu.clone(),
                pace_ms: gfx.renderer.last_timings().pace_ms,
                frame_ms: gfx.renderer.last_timings().frame_ms,
                fence_ms: gfx.renderer.last_timings().fence_ms,
                acquire_ms: gfx.renderer.last_timings().acquire_ms,
                cull_ms: gfx.renderer.last_timings().cull_ms,
                draw_ms: gfx.renderer.last_timings().draw_ms,
                present_ms: gfx.renderer.last_timings().present_ms,
            }),
        };
        hud::build_debug_overlay(&mut debug, &info);
    }
    // The chunk-load benchmark renders a clean top-down view: only terrain, no
    // HUD, entities/player, held item, clouds, or weather — and skipping them
    // also keeps the measured frame times honest.
    let benchmark_running = game.chunk_load_bench.is_some();
    // Vanilla ScreenEffectRenderer's water and fire: part of the 3D pass, so
    // they show even with the GUI hidden, but not while sleeping.
    let screen_effects = !benchmark_running
        && gfx.renderer.is_first_person()
        && !crate::player::is_spectator(game.player.game_mode)
        && !game.player.is_sleeping();
    if screen_effects && game.player.eyes_in_water {
        hud::build_underwater_overlay(
            &mut elements,
            sw,
            sh,
            eye_lightmap_brightness(game),
            game.player.look_dir.y_rot_deg(),
            game.player.look_dir.x_rot_deg(),
        );
    }
    if screen_effects && is_on_fire(EntityKind::Player, game.player.on_fire) {
        elements.push(MenuElement::FireOverlay);
    }
    if !benchmark_running && !game.hide_gui {
        // Vanilla Hud.extractCameraOverlays: vignette, pumpkin, and portal
        // draw under everything else in the HUD.
        let portal_intensity = game
            .player
            .prev_portal_effect_intensity
            .lerp(game.player.portal_effect_intensity, partial_tick);
        let border_warning = game
            .world_border
            .warning_strength(game.player.position.x, game.player.position.z);
        let scoping = game.interaction.is_scoping_view(&gfx.renderer);
        // Two ticks reach the full size, which deterministic shots want.
        let ticks = if game.deterministic {
            2.0
        } else {
            (raw_dt / TICK_RATE).min(2.0)
        };
        game.scope_scale = hud::advance_scope_scale(game.scope_scale, ticks);
        if gfx.renderer.is_first_person() && !scoping {
            game.scope_scale = hud::SCOPE_SCALE_START;
        }
        hud::build_camera_overlays(
            &mut elements,
            sw,
            sh,
            core.menu.gui_scale(sw, sh),
            core.menu
                .options
                .vignette
                .then_some(game.vignette_brightness),
            scoping.then_some(game.scope_scale),
            gfx.renderer.is_first_person() && head_is_carved_pumpkin(&game.player),
            portal_intensity,
            border_warning,
        );
        let is_survival = crate::player::is_survival(game.player.game_mode);
        let air_bubbles = hud::air_bubbles(game.player.air_supply, game.player.eyes_in_water)
            .filter(|_| is_survival);
        // The pop sound only plays while the bubbles render (HUD visible).
        if let Some(bubbles) = &air_bubbles {
            if !game.player.eyes_in_water {
                game.last_bubble_pop_sound_played = 0;
            } else if bubbles.is_popping && game.last_bubble_pop_sound_played != bubbles.popping_pos
            {
                let volume = 0.5 + 0.1 * (bubbles.empty - 3 + 1).max(0) as f32;
                let pitch = 1.0 + 0.1 * (bubbles.empty - 5 + 1).max(0) as f32;
                core.audio.play_player_sound(
                    "ui.hud.bubble_pop",
                    game.player.position,
                    volume,
                    pitch,
                );
                game.last_bubble_pop_sound_played = bubbles.popping_pos;
            }
        }
        // Contextual bar choice (vanilla Hud.nextContextualInfoState): the
        // jump bar takes the slot while controlling a saddled mount, the
        // locator bar while waypoints are tracked; an active jump charge or
        // an XP change within 100 ticks outprioritizes the locator.
        enum BarChoice {
            Jump,
            Xp,
            Locator,
            Empty,
        }
        let can_jump_bar = game.riding_jumpable_vehicle();
        let jump_charge = game.player.jump_riding_scale;
        let xp_prioritized =
            is_survival && game.xp_display_start_tick + 100 > game.tick_count as i64;
        let bar_choice = if game.waypoints.has_waypoints() {
            if can_jump_bar && jump_charge > 0.0 {
                BarChoice::Jump
            } else if xp_prioritized {
                BarChoice::Xp
            } else {
                BarChoice::Locator
            }
        } else if can_jump_bar {
            BarChoice::Jump
        } else if is_survival {
            BarChoice::Xp
        } else {
            BarChoice::Empty
        };
        let show_locator = matches!(bar_choice, BarChoice::Locator);
        let locator_dots = if show_locator {
            let (yaw_deg, pitch_deg) = gfx.renderer.camera_effective_look_deg();
            let cam = crate::world::waypoints::WaypointCamera {
                position: gfx.renderer.camera_render_position(),
                yaw_deg,
                pitch_deg,
                view_rot_proj: gfx.renderer.locator_projection(),
                fov_y_deg: gfx.renderer.camera_fov_degrees(),
            };
            let store = &game.entity_store;
            let entity_eye_pos = |uuid: &uuid::Uuid| {
                store.player_by_uuid(uuid).map(|e| {
                    let block_pos = glam::IVec3::new(
                        e.position.x.floor() as i32,
                        e.position.y.floor() as i32,
                        e.position.z.floor() as i32,
                    );
                    (block_pos, *e.eye_position(partial_tick))
                })
            };
            game.waypoints.extract_dots(
                &cam,
                *game.player.position,
                core.user.uuid,
                &entity_eye_pos,
            )
        } else {
            Vec::new()
        };
        let bar = match bar_choice {
            BarChoice::Jump => hud::ContextualBarKind::JumpableVehicle {
                charge: jump_charge,
            },
            BarChoice::Xp => hud::ContextualBarKind::Experience,
            BarChoice::Locator => hud::ContextualBarKind::Locator {
                dots: &locator_dots,
                arrow_frame_1: game.tick_count % 14 >= 10,
            },
            BarChoice::Empty => hud::ContextualBarKind::Empty,
        };
        // Vanilla `renderMaxAttackIndicator`: the picked entity is living
        // (the `living` lookup, as frames and fireballs are picked too, less
        // a boat, which that store keeps), alive, at full charge, and the
        // weapon is slow enough to matter (delay > 5).
        // TODO: vanilla also skips it when the active item's ATTACK_RANGE
        // component says the hit is out of range (spears).
        let delay = crate::player::interaction::attack_strength_delay(&game.player.attributes);
        let scale = game.interaction.attack_strength_scale(delay);
        let show_full = scale >= 1.0
            && delay > 5.0
            && matches!(game.interaction.target, Some(HitResult::Entity(hit))
                if game
                    .entity_store
                    .living
                    .get(&hit.entity_id)
                    .is_some_and(|e| !crate::entity::is_boat(e.entity_type) && e.health > 0.0));
        let attack = hud::AttackIndicatorState {
            mode: core.menu.options.attack_indicator,
            scale,
            show_full,
        };
        if crate::player::is_spectator(game.player.game_mode) {
            crate::ui::spectator_menu::build_spectator_menu(
                &mut elements,
                &mut game.spectator,
                &game.tab_list,
                sw,
                sh,
                gs,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
        }
        hud::build_hud(
            &mut elements,
            sw,
            sh,
            core.input.selected_slot(),
            game.player.health,
            game.player.absorption,
            game.player.max_health,
            game.hardcore,
            game.player.food,
            game.player.armor,
            air_bubbles,
            game.player.eyes_in_water,
            game.vehicle_health(),
            game.tick_count,
            game.player.experience_level,
            game.player.experience_progress,
            bar,
            game.player.game_mode,
            spectator_crosshair(game),
            game.player.inventory.hotbar_slots(),
            game.player.inventory.offhand(),
            HANDS.map(|hand| game.interaction.item_use(hand)),
            core.menu.main_hand_right(),
            game.tool_highlight_timer,
            game.shown_action_bar(),
            &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            &game.scoreboard,
            &game.player.effects,
            game.effects_screen_panel(sw, sh, gs)
                .is_some_and(|panel| crate::ui::effects_in_inventory::can_see_effects(&panel, sw)),
            &game.boss_bars,
            gfx.renderer.is_first_person(),
            gs,
            &attack,
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
        if core.input.touch().seen() && game.world_has_pointer() {
            let layout = input::touch::TouchLayout {
                width: sw,
                height: sh,
                gs,
            };
            crate::ui::touch_controls::build_touch_controls(
                &mut elements,
                &layout,
                core.input.touch(),
            );
        }
    }

    // Vanilla Hud.extractSleepOverlay sits outside the isHidden gate: above
    // the hotbar/effects/boss bar, below chat and the tab list.
    // TODO: vanilla draws the scoreboard sidebar, action bar, and nameplates
    // above the fade; here they dim under it (build_hud bundles the first two).
    if !benchmark_running {
        hud::build_sleep_overlay(&mut elements, sw, sh, game.player.sleep_counter);
    }

    // Before chat so chat draws over it (vanilla extract order).
    if !benchmark_running && !game.hide_gui {
        game.title.build(&mut elements, sw, sh, gs, partial_tick);
    }

    // F1 hides the closed-chat overlay; an open chat is a screen and renders
    // regardless (vanilla Hud.extractChat vs ChatScreen).
    if !game.hide_gui || game.chat.is_focused() {
        let dialog_open = game.dialog_open();
        let command_tree = game.command_tree.clone();
        // Vanilla `ChatScreen.mouseClicked` offers the click to the chat's own
        // targets before its widgets.
        let chat_takes_click = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        let chat_action = game.chat.build(
            &mut elements,
            crate::ui::chat::ChatBuildContext {
                screen_w: sw,
                screen_h: sh,
                gui_scale: gs,
                cursor: core.input.cursor_pos(),
                covered: dialog_open,
                clicked: core.input.left_just_pressed(),
                shift: core.input.shift_held(),
                command_tree: command_tree.as_deref(),
                advanced_item_tooltips: core.menu.options.advanced_item_tooltips,
                key_bindings: &core.input.key_bindings,
                text_width_fn: &|t, s| gfx.renderer.menu_text_width(t, s),
                spans_width_fn: &|spans, s| gfx.renderer.menu_spans_width(spans, s),
            },
        );
        if let Some(action) = chat_action {
            handle_chat_ui_action(action, core, connection, game);
        }
        if game.chat.is_in_bed() && !dialog_open && !game.chat.has_pending_modal_prompt() {
            let hovered = common::push_button(
                &mut elements,
                core.input.cursor_pos(),
                sw / 2.0 - 100.0 * gs,
                sh - 40.0 * gs,
                200.0 * gs,
                20.0 * gs,
                gs,
                common::FONT_SIZE * gs,
                crate::lang::translate("multiplayer.stopSleeping").unwrap_or("Leave Bed"),
                true,
            );
            if hovered && core.input.left_just_pressed() && !chat_takes_click {
                core.audio.play_ui_click();
                game.stop_sleeping_requested = true;
            }
        }
    }

    if core.input.performing_action(input::Action::ViewPlayerList)
        && !game.hide_gui
        && !game.paused
        && !game.gui_open()
        && !game.chat.is_open()
        && !game.dead
        && !game.full_screen_open()
    {
        let r = &gfx.renderer;
        crate::ui::player_tab::build_player_tab_overlay(
            &mut elements,
            sw,
            &game.tab_list,
            &game.scoreboard,
            game.online_mode,
            gs,
            &|spans, s| r.menu_spans_width(spans, s),
        );
    }

    // Vanilla Hud.extractSubtitleOverlay: drawn last when no screen or an
    // in-game one is open (then even with F1), else here under the screen.
    // The queue is empty while the option is off.
    let subtitle_now = std::time::Instant::now();
    for ev in core.audio.take_subtitle_events() {
        game.subtitles
            .on_play_sound(&ev.key, *ev.pos, ev.range, subtitle_now);
    }
    let in_game_ui = game.in_game_ui() && !game.dialog_open();
    let mut subtitles = Vec::new();
    if core.menu.options.show_subtitles && !benchmark_running && (!game.hide_gui || in_game_ui) {
        let (yaw_deg, pitch_deg) = gfx.renderer.camera_effective_look_deg();
        game.subtitles.build(
            &mut subtitles,
            sw,
            sh,
            gs,
            gfx.renderer.camera_render_position(),
            yaw_deg,
            pitch_deg,
            subtitle_now,
            &|t, s| gfx.renderer.menu_text_width(t, s),
        );
    }
    if !in_game_ui && !game.input_live() {
        elements.append(&mut subtitles);
    }

    if let Some(switcher) = &mut game.game_mode_switcher {
        crate::ui::game_mode_switcher::build_game_mode_switcher(
            &mut elements,
            switcher,
            sw,
            sh,
            core.input.cursor_pos(),
            gs,
        );
    }

    if let Some(ref mut bench) = game.benchmark {
        let entity_count = game.entity_store.living.len() as u32;
        let done = bench.record_frame(
            raw_dt * 1000.0,
            gfx.renderer.last_timings(),
            gfx.renderer.loaded_chunk_count(),
            entity_count,
        );
        let progress = bench.progress();
        elements.push(MenuElement::Rect {
            x: sw * 0.25,
            y: 16.0,
            w: sw * 0.5,
            h: 8.0,
            corner_radius: 4.0,
            color: [1.0, 1.0, 1.0, 0.1],
        });
        elements.push(MenuElement::Rect {
            x: sw * 0.25,
            y: 16.0,
            w: sw * 0.5 * progress,
            h: 8.0,
            corner_radius: 4.0,
            color: [0.294, 0.871, 0.498, 0.8],
        });
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 28.0,
            text: format!("Benchmarking... {:.0}%", progress * 100.0),
            scale: 8.0 * gs,
            color: [1.0, 1.0, 1.0, 1.0],
            centered: true,
        });
        if done {
            let bench = game.benchmark.take().unwrap();
            game.benchmark_result = Some(bench.finish(&core.data_dirs.game_dir));
            game.benchmark_upload = None;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    }

    if let Some(ref result) = game.benchmark_result {
        let lines = [
            format!("GPU: {}", result.gpu),
            format!(
                "{}x{} / RD {} / {} chunks / {} entities",
                result.resolution[0],
                result.resolution[1],
                result.render_distance,
                result.peak_chunk_count,
                result.peak_entity_count,
            ),
            format!("Avg FPS: {:.0}", result.avg_fps),
            format!("Min: {:.0} / Max: {:.0}", result.min_fps, result.max_fps),
            format!(
                "Frame: {:.2}ms / P1: {:.2}ms / P99: {:.2}ms",
                result.avg_frame_ms, result.p1_frame_ms, result.p99_frame_ms
            ),
            format!(
                "Fence: {:.2}ms / Cull: {:.2}ms / Draw: {:.2}ms",
                result.avg_fence_ms, result.avg_cull_ms, result.avg_draw_ms
            ),
            format!(
                "{} spikes (>{:.0}ms) - Saved to benchmark.json",
                result.spike_count, 8.0
            ),
        ];
        let json = serde_json::to_string_pretty(result).unwrap_or_default();
        let status = game
            .benchmark_upload
            .as_ref()
            .map(|h| h.lock().unwrap().clone());
        let action = common::push_results_overlay(
            &mut elements,
            sw,
            sh,
            gs,
            sh / 2.0 - 90.0,
            "Benchmark Complete",
            &lines,
            status.as_ref(),
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            core.input.escape_pressed(),
        );
        apply_result_action(action, ResultKind::Fps, status, json, core, gfx, game);
    }

    if let Some(mut bench) = game.chunk_load_bench.take() {
        let count = gfx.renderer.loaded_chunk_count();
        match bench.update(
            count,
            raw_dt * 1000.0,
            gfx.renderer.last_timings(),
            prev_phases,
        ) {
            ChunkLoadStep::Wait => {
                game.chunk_load_bench = Some(bench);
            }
            ChunkLoadStep::Load(rd) => {
                apply_render_distance(core, game, connection, rd);
                game.chunk_load_bench = Some(bench);
            }
            ChunkLoadStep::Done(result) => {
                end_chunk_load(core, game, connection);
                result.save(&core.data_dirs.game_dir);
                game.chunk_load_result = Some(*result);
                game.chunk_load_upload = None;
                core.apply_cursor_grab(&gfx.window, Some(game));
            }
        }
    }

    if let Some(ref bench) = game.chunk_load_bench {
        let progress = format!("run {}/{}", bench.current_run(), bench.total_runs());
        let label = if bench.resetting() {
            format!("Resetting world... ({progress})")
        } else {
            format!(
                "Loading RD {}... {} chunks ({progress})",
                bench.target_rd(),
                bench.loaded()
            )
        };
        elements.push(MenuElement::Text {
            x: sw / 2.0,
            y: 28.0,
            text: label,
            scale: 8.0 * gs,
            color: [1.0, 1.0, 1.0, 1.0],
            centered: true,
        });
    }

    if let Some(ref result) = game.chunk_load_result {
        let rd_line = if result.effective_rd != result.target_rd {
            format!(
                "Render Distance: {} (server-capped to {})",
                result.target_rd, result.effective_rd
            )
        } else if result.achieved_rd < result.target_rd {
            format!(
                "Render Distance: {} (server loaded ~{})",
                result.target_rd, result.achieved_rd
            )
        } else {
            format!("Render Distance: {}", result.target_rd)
        };
        let mut lines = vec![
            rd_line,
            format!(
                "Loaded {} chunks in {:.2}s (avg of {} runs)",
                result.chunk_count, result.load_secs, result.runs
            ),
            format!(
                "{:.0} chunks/sec - first chunk in {:.2}s",
                result.chunks_per_sec, result.time_to_first_secs
            ),
            format!(
                "Frame while loading: avg {:.1}ms / worst {:.1}ms",
                result.avg_frame_ms, result.worst_frame_ms
            ),
            format!("GPU: {} / Vulkan {}", result.gpu, result.vulkan),
            format!(
                "{} {} / {} threads / v{} / {}x{}",
                result.os,
                result.arch,
                result.cpu_threads,
                result.version,
                result.resolution[0],
                result.resolution[1],
            ),
            "Saved to chunk_load.json".to_string(),
        ];
        if crate::benchmark::is_debug_build() {
            lines.push("Debug build - frame times are not representative".to_string());
        }
        let json = serde_json::to_string_pretty(result).unwrap_or_default();
        let status = game
            .chunk_load_upload
            .as_ref()
            .map(|h| h.lock().unwrap().clone());
        let action = common::push_results_overlay(
            &mut elements,
            sw,
            sh,
            gs,
            sh / 2.0 - 100.0,
            "Chunk Load Complete",
            &lines,
            status.as_ref(),
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            core.input.escape_pressed(),
        );
        apply_result_action(action, ResultKind::ChunkLoad, status, json, core, gfx, game);
    }

    // A dialog is the top screen: the screens under it keep their state
    // (vanilla's `previousScreen`) but neither draw nor take input. The Hud
    // still draws, so chat keeps its unfocused backlog.
    let dialog_open = game.dialog_open();
    if game.options_from_game && !dialog_open {
        core.menu.server_render_distance = game.server_render_distance;
        let mut menu_input = core.build_menu_input(dt);
        // Chat consumed the enter/tab latches earlier this frame; hand them on.
        if !menu_input.binding_capture {
            menu_input.enter = enter;
            menu_input.tab = tab;
        }
        let r = &gfx.renderer;
        let result = core
            .menu
            .build(sw, sh, &menu_input, &mut core.input.key_bindings, |t, s| {
                r.menu_text_width(t, s)
            });
        elements.extend(result.elements);
        core.input.clear_just_pressed_actions();
        core.sync_display_mode(&gfx.window);
    } else if let Some(win) = game.win_screen.as_mut() {
        // Its end portal covers everything drawn before it.
        elements.clear();
        let r = &gfx.renderer;
        let finished = win.build(
            &mut elements,
            sw,
            sh,
            gs,
            dt,
            credits_key_mask(|code| core.input.key_pressed(code)),
            credits_key_mask(|code| core.input.key_just_pressed(code)),
            &|spans| r.menu_spans_width(spans, common::FONT_SIZE),
        );
        if finished {
            // The `onFinished` `ClientPacketListener` gave it.
            game.win_screen = None;
            core.send_respawn(connection, game);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    } else if game.death_screen_open && !dialog_open {
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed() && !game.respawn_sent;
        death_action = if game.death_confirm {
            death::build_death_confirm(
                &mut elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                death::buttons_ready(game.death_confirm_ticks),
            )
        } else {
            let buttons_enabled =
                !game.respawn_sent && death::buttons_ready(game.death_screen_ticks);
            let r = &gfx.renderer;
            death::build_death_screen(
                &mut elements,
                sw,
                sh,
                cursor,
                clicked,
                gs,
                &game.death_message,
                game.player.score,
                game.hardcore,
                buttons_enabled,
                &|t, s| r.menu_text_width(t, s),
            )
        };
        core.input.clear_just_pressed_actions();
    } else if game.paused && !matches!(game.pause_screen, PauseScreen::Hidden) && !dialog_open {
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        // Vanilla `PauseScreen.extractBackground`: blurred while the menu
        // shows; F3+Esc's hidden pause draws nothing.
        elements.push(MenuElement::BlurBackground);
        pause_action = pause::build_pause_menu(
            &mut elements,
            sw,
            sh,
            cursor,
            clicked,
            gs,
            game.pause_screen,
            game.server_render_distance,
            game.singleplayer,
        );
        core.input.clear_just_pressed_actions();
    }

    let mut player_preview = None;
    let mut book_preview = None;
    let mut entity_preview = None;
    let mut screen_cursor = CursorIcon::Default;
    let mut cursor_blocked = false;
    if (game.inventory_open || game.open_container.is_some()) && !dialog_open {
        let cursor = core.input.cursor_pos();
        let raw_left = core.input.left_just_pressed();
        let raw_right = core.input.right_just_pressed();
        let recipe_context = if game.inventory_open {
            Some((
                crate::ui::recipe_book::RecipeBookScreenSpec::player(0),
                game.player.inventory.slots().to_vec(),
            ))
        } else {
            game.open_container
                .as_ref()
                .and_then(|container| match container.screen {
                    ContainerScreen::CraftingTable => Some((
                        crate::ui::recipe_book::RecipeBookScreenSpec::crafting_table(container.id),
                        container.slots.clone(),
                    )),
                    ContainerScreen::Furnace(variant) => Some((
                        crate::ui::recipe_book::RecipeBookScreenSpec::furnace(
                            container.id,
                            variant.recipe_book_type(),
                        ),
                        container.slots.clone(),
                    )),
                    _ => None,
                })
        };
        if recipe_context.is_none() && game.recipe_book_ui.has_screen() {
            game.recipe_book_ui
                .reset_for_closed_screen(&mut game.recipe_book);
        }
        let recipe_selection_key = !game.recipe_book_ui.captures_typing()
            && (core.input.key_just_pressed(winit::keyboard::KeyCode::Space)
                || core.input.key_just_pressed(winit::keyboard::KeyCode::Enter)
                || core
                    .input
                    .key_just_pressed(winit::keyboard::KeyCode::NumpadEnter));
        let recipe_frame = recipe_context.as_ref().map(|(spec, slots)| {
            crate::ui::recipe_book::handle_input(
                &mut game.recipe_book_ui,
                &mut game.recipe_book,
                &connection.packet_tx,
                *spec,
                sw,
                sh,
                gs,
                cursor,
                raw_left,
                raw_right,
                core.input.shift_held(),
                recipe_selection_key,
                &text_events,
                slots,
                &|t, s| gfx.renderer.menu_text_width(t, s),
            )
        });
        let book_blocks_pointer = recipe_context
            .as_ref()
            .zip(recipe_frame.as_ref())
            .is_some_and(|((spec, _), frame)| {
                frame.consumed_left_click
                    || frame.consumed_right_click
                    || crate::ui::recipe_book::click_hits_book(
                        &game.recipe_book,
                        spec.kind,
                        sw,
                        sh,
                        gs,
                        cursor,
                    )
            });
        // Key shortcuts stay quiet while a text field (anvil rename or recipe
        // search) types.
        let keys_live = !game.wants_text_input();
        let menu_scroll = core.input.consume_menu_scroll_xy();
        let bundle_scrolls = bundle_takes_scroll(game);
        let input = crate::ui::container::ContainerInput {
            left_pressed: raw_left && !book_blocks_pointer,
            right_pressed: raw_right && !book_blocks_pointer,
            mouse_pressed: core.input.mouse_just_pressed() && !book_blocks_pointer,
            mouse_released: core.input.mouse_just_released(),
            left_held: core.input.left_held() && !book_blocks_pointer,
            right_held: core.input.right_held() && !book_blocks_pointer,
            cursor_moved: core.input.cursor_moved_this_frame(),
            middle_pressed: core
                .input
                .key_bindings
                .inputs_for_action(Action::PickBlock)
                .any(|key| {
                    (keys_live || !matches!(key, InputKey::Keyboard(_)))
                        && core.input.input_just_pressed(key)
                })
                && !book_blocks_pointer,
            shift: core.input.shift_held(),
            hotbar_swap: keys_live
                .then(|| core.input.hotbar_key_just_pressed())
                .flatten(),
            swap_offhand: keys_live && core.input.action_input_just_pressed(Action::SwapOffhand),
            throw: keys_live && core.input.action_input_just_pressed(Action::DropItem),
            throw_all: core.input.ctrl_held(),
        };
        // The anvil rename field consumes this frame's typing; a changed
        // accepted name goes to the server (vanilla `onNameChanged`).
        if let Some(c) = &mut game.open_container
            && let Some(state) = &mut c.anvil
            && let Some(name) =
                crate::ui::anvil::update_rename(state, &c.slots, &text_events, &|s| {
                    gfx.renderer.menu_text_width(s, common::FONT_SIZE)
                })
        {
            connection.packet_tx.send(GamePacket::RenameItem { name });
        }
        let main_x_offset = recipe_frame.map_or(0.0, |frame| frame.main_x_offset);
        let (mut effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let recipe_book_visible = recipe_frame.is_some_and(|frame| frame.visible);
        let hide_main_for_book = recipe_frame.is_some_and(|frame| frame.visible && frame.narrow);
        let mut deferred_recipe_cursor = pomme_item::ItemStack::Empty;
        let (clicked_outside, ops, hovered, pointer) = if hide_main_for_book {
            // `AbstractRecipeBookScreen`: a narrow screen with the book open
            // shows only the screen's background behind it, and the book
            // takes every click.
            let cursor = core.input.cursor_pos();
            match game.open_container.as_ref().map(|c| (c.screen, &c.data)) {
                Some((ContainerScreen::CraftingTable, _)) => {
                    crate::ui::crafting_table::push_crafting_table_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        0.0,
                    );
                }
                Some((ContainerScreen::Furnace(variant), data)) => {
                    crate::ui::furnace::push_furnace_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        variant,
                        data,
                        0.0,
                    );
                }
                _ => {
                    let (_, preview) = crate::ui::inventory::push_inventory_background(
                        &mut elements,
                        sw,
                        sh,
                        gs,
                        0.0,
                        cursor,
                        &game.player.inventory,
                    );
                    elements.append(&mut effects);
                    player_preview = Some(preview);
                }
            }
            (false, Vec::new(), None, false)
        } else if let Some(container) = &mut game.open_container {
            let result = match container.screen {
                ContainerScreen::CraftingTable => crate::ui::crafting_table::build_crafting_table(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    main_x_offset,
                    recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                ),
                ContainerScreen::Furnace(variant) => crate::ui::furnace::build_furnace(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    variant,
                    &container.slots,
                    &container.data,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    main_x_offset,
                    recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Chest { rows } => crate::ui::chest::build_chest(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    rows,
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                ),
                ContainerScreen::ShulkerBox
                | ContainerScreen::Hopper
                | ContainerScreen::Dispenser => crate::ui::chest::build_grid_screen(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.screen.click_kind(),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::BrewingStand => crate::ui::brewing_stand::build_brewing_stand(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.data,
                    // 26.3 added the total fuel and brew time data slots.
                    crate::version::session_protocol() >= 777,
                    container.click_kind(&game.recipe_book),
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Crafter => crate::ui::crafter::build_crafter(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.data,
                    crate::player::is_spectator(game.player.game_mode),
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Anvil => crate::ui::anvil::build_anvil(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    &container.slots,
                    &container.data,
                    &container.title,
                    container.anvil.as_ref().expect("anvil screen has state"),
                    game.player.experience_level,
                    crate::player::is_creative(game.player.game_mode),
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &|t, s| gfx.renderer.menu_text_width(t, s),
                ),
                ContainerScreen::Smithing => {
                    let result = crate::ui::smithing::build_smithing(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        container.click_kind(&game.recipe_book),
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .smithing
                            .as_ref()
                            .expect("smithing screen has state"),
                        partial_tick,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    entity_preview = Some(result.armor_stand);
                    result.container
                }
                ContainerScreen::Stonecutter => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let result = crate::ui::stonecutter::build_stonecutter(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        kind,
                        &mut container.slots,
                        &mut container.data,
                        &container.title,
                        container
                            .stonecutter
                            .as_mut()
                            .expect("stonecutter screen has state"),
                        TooltipContext::new(&game.registries, &game.maps),
                        core.menu.options.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    // `SimpleSoundInstance.forUI`, at its 0.25 volume.
                    if result.button.is_some() {
                        core.audio
                            .play_ui_sound("ui.stonecutter.select_recipe", 0.25, 1.0);
                    }
                    result
                }
                ContainerScreen::CartographyTable => cartography_table::build_cartography_table(
                    &mut elements,
                    sw,
                    sh,
                    core.input.cursor_pos(),
                    &input,
                    container.click_kind(&game.recipe_book),
                    &container.slots,
                    &container.title,
                    &game.cursor_item,
                    &mut game.inv_drag,
                    &mut game.inv_last_click,
                    gs,
                    &game.maps,
                    game.recipe_book.item_tags(),
                    &|spans, s| gfx.renderer.menu_spans_width(spans, s),
                ),
                ContainerScreen::Loom => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let result = build_loom(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        &mut container.slots,
                        &mut container.data,
                        &container.title,
                        container.loom.as_mut().expect("loom screen has state"),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                    );
                    if result.button.is_some() {
                        core.audio
                            .play_ui_sound("ui.loom.select_pattern", 0.25, 1.0);
                    }
                    result
                }
                ContainerScreen::Merchant => {
                    let scroll = if bundle_scrolls { 0.0 } else { menu_scroll.1 };
                    let kind = container.click_kind(&game.recipe_book);
                    let merchant = container
                        .merchant
                        .as_mut()
                        .expect("merchant screen has state");
                    let keys = widget_keys(&core.input);
                    let frame = crate::ui::merchant::build_merchant(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        scroll,
                        keys,
                        kind,
                        &container.slots,
                        &container.title,
                        merchant,
                        TooltipContext::new(&game.registries, &game.maps),
                        core.menu.options.advanced_item_tooltips,
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    if let Some(index) = frame.select_trade {
                        core.audio.play_ui_sound("ui.button.click", 1.0, 1.0);
                        // `MerchantScreen.postButtonClick`: the payments move
                        // locally, then the server is told the trade.
                        merchant.select_trade(&mut container.slots, index);
                        let server_index = merchant.offers[index as usize].index;
                        let inv = container.inv_slots();
                        for (slot, stack) in container.slots[inv].iter().enumerate() {
                            game.player.inventory.set_slot(slot + 9, stack.clone());
                        }
                        connection.packet_tx.send(GamePacket::SelectTrade {
                            index: server_index,
                        });
                    }
                    frame.container
                }
                ContainerScreen::Beacon => {
                    let kind = container.click_kind(&game.recipe_book);
                    let frame = build_beacon(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        widget_keys(&core.input),
                        kind,
                        &container.slots,
                        &container.data,
                        container.beacon.as_mut().expect("beacon screen has state"),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                    );
                    if frame.pressed {
                        core.audio.play_ui_click();
                    }
                    if let Some((primary, secondary)) = frame.confirmed {
                        connection
                            .packet_tx
                            .send(GamePacket::SetBeacon { primary, secondary });
                    }
                    cursor_blocked = frame.not_allowed;
                    frame.container
                }
                ContainerScreen::Enchantment => {
                    let result = crate::ui::enchantment::build_enchantment(
                        &mut elements,
                        sw,
                        sh,
                        core.input.cursor_pos(),
                        &input,
                        &container.slots,
                        &container.data,
                        &container.title,
                        container
                            .enchant
                            .as_ref()
                            .expect("enchantment screen has state"),
                        partial_tick,
                        &game.registries,
                        game.player.experience_level,
                        crate::player::is_creative(game.player.game_mode),
                        &game.cursor_item,
                        &mut game.inv_drag,
                        &mut game.inv_last_click,
                        gs,
                        &|t, s| gfx.renderer.menu_text_width(t, s),
                        &|t, s| gfx.renderer.menu_text_width_sga(t, s),
                    );
                    book_preview = Some(result.book);
                    result.container
                }
            };
            if let Some(button_id) = result.button {
                connection.packet_tx.send(GamePacket::ContainerButtonClick {
                    container_id: container.id,
                    button_id: button_id as i32,
                });
            }
            (
                result.clicked_outside,
                result.ops,
                result.hovered,
                result.pointer,
            )
        } else {
            let result = crate::ui::inventory::build_inventory(
                &mut elements,
                sw,
                sh,
                core.input.cursor_pos(),
                &input,
                &game.player.inventory,
                &game.cursor_item,
                &mut game.inv_drag,
                &mut game.inv_last_click,
                gs,
                main_x_offset,
                recipe_book_visible.then_some(&mut deferred_recipe_cursor),
                effects,
            );
            player_preview = Some(result.player_preview);
            (result.clicked_outside, result.ops, result.hovered, false)
        };

        if let Some((spec, _)) = recipe_context.as_ref()
            && ops
                .iter()
                .filter_map(|op| op.slot_num())
                .any(|slot| spec.crafting_slots.contains(&(slot as usize)))
        {
            game.recipe_book_ui
                .crafting_slot_clicked(&mut game.recipe_book);
        }

        if let (Some((spec, _)), Some(frame)) = (recipe_context.as_ref(), recipe_frame) {
            crate::ui::recipe_book::render(
                &mut elements,
                &mut game.recipe_book_ui,
                &game.recipe_book,
                *spec,
                frame,
                sw,
                sh,
                gs,
                cursor,
                core.input.ctrl_held(),
                &|t, s| gfx.renderer.menu_text_width(t, s),
            );
            if frame.visible {
                let shown_cursor = if hide_main_for_book {
                    &game.cursor_item
                } else {
                    &deferred_recipe_cursor
                };
                crate::ui::container::push_cursor_stack(
                    &mut elements,
                    cursor,
                    frame.panel_scale,
                    shown_cursor,
                );
            }
        }

        close_inventory = clicked_outside;
        screen_cursor = if cursor_blocked {
            CursorIcon::NotAllowed
        } else {
            common::cursor_icon(pointer)
        };

        let menu_id = game.open_container.as_ref().map_or(0, |c| c.id);
        // Vanilla `onMouseClickAction`: a shift-click or number-key swap on a
        // bundle unselects it before the click goes out.
        for op in &ops {
            use crate::player::click::{ClickOperation, QuickMoveClick};
            let slot = match op {
                ClickOperation::QuickMove(
                    QuickMoveClick::Left { slot } | QuickMoveClick::Right { slot },
                ) => *slot,
                ClickOperation::Swap(click) => click.source_slot,
                _ => continue,
            };
            unselect_bundle(game, &connection.packet_tx, menu_id, slot, 0);
        }
        send_container_clicks(game, connection, &core.audio, ops);

        let bundle_tooltip = bundle_slot_hover(
            &mut elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            menu_id,
            hovered,
            0,
            false,
            menu_scroll,
            (core.input.cursor_pos(), sw, sh, gs),
        );
        if !bundle_tooltip
            && let Some(slot) = hovered
            && game.cursor_item.is_empty()
            && let Some(stack) = game
                .menu_slots()
                .get(usize::from(slot))
                .and_then(pomme_item::ItemStack::as_present)
        {
            crate::ui::common::push_stack_tooltip(
                &mut elements,
                stack,
                TooltipContext::new(&game.registries, &game.maps),
                core.menu.options.advanced_item_tooltips,
                core.input.cursor_pos(),
                sw,
                sh,
                gs,
            );
        }
        if let Some(lines) = effect_tooltip {
            crate::ui::common::push_tooltip_lines(&mut elements, cursor, sw, sh, gs, lines);
        }
        core.input.clear_just_pressed_actions();
    }

    if game.creative_inventory_open && !dialog_open {
        // Vanilla `addSlotListener` broadcasts as the screen opens.
        if std::mem::take(&mut game.creative_listener_added) {
            broadcast_creative_slots(game, connection);
        }
        let cursor = core.input.cursor_pos();
        let clicked = core.input.left_just_pressed();
        let middle_clicked = core
            .input
            .key_bindings
            .inputs_for_action(Action::PickBlock)
            .any(|key| {
                (!game.wants_text_input() || !matches!(key, InputKey::Keyboard(_)))
                    && core.input.input_just_pressed(key)
            });
        let right_clicked = core.input.right_just_pressed();
        let scroll = core.input.consume_menu_scroll_xy();
        let (scroll_delta, bundle_scroll) = if bundle_takes_scroll(game) {
            (0.0, scroll)
        } else {
            (scroll.1, (0.0, 0.0))
        };
        let mut bundle = game.bundle_click(0);
        // `typed`/`backspace` come from the frame's single drain up top; a
        // second drain here would always read empty.
        // Vanilla's focused search box takes every key, the drop key included.
        let drop = (!game.wants_text_input() && core.input.drop_key_just_pressed())
            .then(|| core.input.ctrl_held());
        let (effects, effect_tooltip) = game.screen_effects(sw, sh, gs, cursor, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
        let operator_tab = core.menu.options.controls.operator_items_tab
            && game.player.can_use_game_master_blocks();
        game.creative_state.set_operator_tab(operator_tab.then(|| {
            crate::ui::creative_inventory::operator_stacks(
                &game.registries,
                &game.placeable_paintings,
            )
        }));
        let action = crate::ui::creative_inventory::build_creative_inventory(
            &mut elements,
            &mut game.creative_state,
            sw,
            sh,
            cursor,
            clicked,
            middle_clicked,
            right_clicked,
            scroll_delta,
            &text_events,
            core.input.action_input_just_pressed(Action::OpenChat),
            core.input.hotbar_key_just_pressed(),
            core.input.action_input_just_pressed(Action::SwapOffhand),
            drop,
            game.player.drop_spam.can_drop(),
            &game.player.inventory,
            TooltipContext::new(&game.registries, &game.maps),
            gs,
            core.menu.options.advanced_item_tooltips,
            core.input.left_held(),
            core.input.right_held(),
            core.input.cursor_moved_this_frame(),
            core.input.shift_held(),
            &|t, s| gfx.renderer.menu_text_width(t, s),
            effects,
            &mut bundle,
        );
        let unselected = bundle.unselected;
        game.finish_bundle_click(0, bundle, &core.audio);
        if let Some(slot) = unselected {
            let packet_offset = game.creative_state.bundle_packet_offset();
            unselect_bundle(game, &connection.packet_tx, 0, slot, packet_offset);
        }
        if let Some(lines) = effect_tooltip {
            crate::ui::common::push_tooltip_lines(&mut elements, cursor, sw, sh, gs, lines);
        }
        player_preview = crate::ui::creative_inventory::player_preview(
            &game.creative_state,
            sw,
            sh,
            cursor,
            &game.player.inventory,
            gs,
        );
        match action {
            crate::ui::creative_inventory::CreativeAction::SetSlot(slot_num, item) => {
                set_creative_slot(game, connection, slot_num, item);
                broadcast_creative_slots(game, connection);
            }
            crate::ui::creative_inventory::CreativeAction::SetSlots(items) => {
                for (slot_num, item) in items {
                    set_creative_slot(game, connection, slot_num, item);
                }
                broadcast_creative_slots(game, connection);
            }
            // The swing of `player.drop` goes first, then the dropped stack,
            // then the slot it left.
            // TODO: vanilla's client `LivingEntity.drop` also starts the local
            // arm swing; only the packet is sent here, as for the world drop.
            crate::ui::creative_inventory::CreativeAction::DropItem(item) => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, item);
            }
            crate::ui::creative_inventory::CreativeAction::DropSlot {
                slot,
                dropped,
                remaining,
            } => {
                send_use_swing(&connection.packet_tx, InteractionHand::MainHand);
                drop_creative_item(game, connection, dropped);
                set_creative_slot(game, connection, slot, remaining);
            }
            crate::ui::creative_inventory::CreativeAction::None => {}
        }
        bundle_slot_hover(
            &mut elements,
            game,
            &connection.packet_tx,
            gfx.renderer.render_assets(),
            0,
            game.creative_state.hovered_slot,
            game.creative_state.bundle_packet_offset(),
            true,
            bundle_scroll,
            (cursor, sw, sh, gs),
        );
        core.input.clear_just_pressed_actions();
    }

    build_server_screens(
        &mut elements,
        sw,
        sh,
        gs,
        core,
        gfx,
        connection,
        game,
        Some(game.tick_count),
        &text_events,
    );

    if let Some(editor) = game.sign_editor.as_mut() {
        // `Font.width`, in GUI units.
        let width = |s: &str| gfx.renderer.menu_text_width(s, common::FONT_SIZE).ceil();
        let changed = editor.handle_text_input(&text_events, &width);
        let done = editor.build(
            &mut elements,
            sw,
            sh,
            gs,
            core.input.cursor_pos(),
            core.input.left_just_pressed(),
            &width,
        );
        if changed {
            game.apply_sign_edit();
        }
        let invalid = !game.sign_edit_valid();
        if invalid && !done {
            tracing::info!("Closing the sign editor: its sign is gone or out of reach");
        }
        if done || invalid {
            game.close_sign_editor(&connection.packet_tx);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        core.input.clear_just_pressed_actions();
    }

    // Above screens and under toasts, shown with F1 too.
    if !benchmark_running && !game.deterministic && core.menu.options.show_autosave_indicator {
        let alpha = game
            .last_saving_indicator_value
            .lerp(game.saving_indicator_value, partial_tick)
            .clamp(0.0, 1.0);
        if (alpha * 255.0).floor() > 0.0 {
            hud::build_saving_indicator(&mut elements, sw, sh, gs, alpha, &|t, s| {
                gfx.renderer.menu_text_width(t, s)
            });
        }
    }

    // Vanilla Gui.update() runs the toast manager every frame regardless of
    // screens or F1; only rendering is gated (ToastManager.extractRenderState).
    for event in game.toasts.update() {
        core.audio.play_ui_sound(event, 1.0, 1.0);
    }
    if !benchmark_running && !game.hide_gui {
        game.toasts.build(&mut elements, sw, gs, &|spans, s| {
            gfx.renderer.menu_spans_width(spans, s)
        });
    }

    // Vanilla `DebugScreenOverlay`: above toasts, shown with the GUI hidden
    // (F1) only while a screen is open, and never over Debug Options.
    if !benchmark_running
        && (!game.hide_gui || !game.input_live())
        && !(game.options_from_game && core.menu.is_debug_options())
    {
        debug_entries::push_debug_columns(&mut elements, &debug, sw, gs, &|t, s| {
            gfx.renderer.menu_text_width(t, s)
        });
    }
    elements.append(&mut subtitles);
    crate::ui::common::resolve_item_cooldowns(
        &mut elements,
        &game.interaction.item_cooldowns,
        partial_tick,
    );

    if screen_cursor != game.screen_cursor {
        game.screen_cursor = screen_cursor;
        gfx.window.set_cursor(screen_cursor);
    }

    if game.chat.is_open() && !dialog_open && core.input.cursor_moved_this_frame() {
        let link = game
            .chat
            .hovering_clickable(core.input.cursor_pos(), core.input.shift_held());
        gfx.window.set_cursor(crate::ui::common::cursor_icon(link));
    }

    // Chat consumes keys, not clicks; nothing else clears them while only chat
    // is open, so drop them here to keep stray clicks out of the live sim.
    if game.chat.is_open() {
        core.input.clear_just_pressed_actions();
    }

    let swing_progress = HANDS.map(|hand| game.interaction.swing_progress(hand, partial_tick));
    let use_anim = HANDS.map(|hand| game.interaction.use_animation(hand, partial_tick));
    let destroy_info = game.interaction.destroy_stage().map(|(pos, stage)| {
        let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
        (pos, stage, state)
    });
    let block_outline = block_outline(game, core.input.selected_slot());

    use crate::entity::glowing::{appears_glowing, outline_color, scoreboard_name};
    use crate::renderer::pipelines::entity_renderer::Visibility;
    let spectating = crate::player::is_spectator(game.player.game_mode);
    let spectator_outlines = spectating && core.input.performing_action(Action::SpectatorOutlines);
    let viewer = scoreboard_name(&game.tab_list, core.user.uuid, Some(core.user.uuid));
    // Both take the entity's scoreboard name lazily: it's only needed when the
    // entity glows or is invisible.
    let outline = |glowing: bool, is_player: bool, name: &dyn Fn() -> String| {
        appears_glowing(glowing, is_player, spectator_outlines)
            .then(|| outline_color(&game.scoreboard, &name()))
    };
    // Vanilla `Entity.isInvisibleTo`, against the local player.
    let visibility = |invisible: bool, name: &dyn Fn() -> String| {
        if !invisible {
            Visibility::Visible
        } else if spectating || game.scoreboard.sees_friendly_invisible(&viewer, &name()) {
            Visibility::Seen
        } else {
            Visibility::Hidden
        }
    };

    let world_light = WorldLight {
        chunks: &game.chunk_store,
        table: game.block_registry.block_state_table(),
    };
    let player_eye = game
        .player
        .prev_position
        .lerp(game.player.position, partial_tick as f64)
        + glam::dvec3(0.0, f64::from(game.player.target_eye_height()), 0.0);
    let player_light = entity_light(
        &world_light,
        EntityKind::Player,
        player_eye,
        game.player.on_fire,
        0,
    );
    // `Minecraft.getCameraEntity().getEyePosition`.
    let camera_eye = match game.camera_entity {
        Some(id) => game
            .entity_store
            .living
            .get(&id)
            .map(|e| *e.eye_position(partial_tick)),
        None => Some(*player_eye),
    };

    let mut entity_renders: Vec<EntityRenderInfo> = if benchmark_running {
        Vec::new()
    } else {
        // Vanilla `LevelExtractor` skips the camera entity unless the camera
        // is detached.
        let first_person = gfx.renderer.is_first_person();
        let mut images = Vec::new();
        let passengers: HashSet<i32> = game
            .vehicle_passengers
            .values()
            .flatten()
            .copied()
            .collect();
        let mut renders = game
            .entity_store
            .living
            .iter()
            .filter(|&(&id, _)| !(first_person && game.camera_entity == Some(id)))
            .map(|(&entity_id, e)| {
                let interp_pos = e.prev_position.lerp(e.position, partial_tick as f64);
                let extras = entity_extras(
                    entity_id,
                    e,
                    partial_tick,
                    game.sky_state.game_time as i64,
                    game.recipe_book.item_tags(),
                );
                let is_sleeping = e.sleeping_pos.is_some();
                let (radius, strength) = crate::entity::shadow::of_living(e);

                let name = || e.scoreboard_name(&game.tab_list);
                let head_y_rot_deg =
                    lerp_angle(e.prev_head_y_rot_deg, e.head_y_rot_deg, partial_tick);
                let x_rot_deg = e
                    .prev_look_dir
                    .x_rot_deg()
                    .lerp(e.look_dir.x_rot_deg(), partial_tick);
                let info = EntityRenderInfo {
                    position: interp_pos + extras.render_offset,
                    outline_color: outline(
                        e.is_glowing,
                        e.entity_type == EntityKind::Player,
                        &name,
                    ),
                    // `IllusionerRenderer.isBodyVisible`.
                    visibility: if e.entity_type == EntityKind::Illusioner {
                        Visibility::Visible
                    } else {
                        visibility(e.is_invisible, &name)
                    },
                    pack_shadow: if game.riding_vehicle_id == Some(entity_id) {
                        PackShadow::Player
                    } else if game.tab_list.is_spectator(e) {
                        PackShadow::Spectator
                    } else {
                        PackShadow::Entity
                    },
                    light: entity_light(
                        &world_light,
                        e.entity_type,
                        e.eye_position(partial_tick),
                        e.on_fire_flag(),
                        e.dark_ticks,
                    ),
                    skin_parts: e.skin_parts,
                    head_y_rot_deg,
                    head_x_rot_deg: sleeping_head_pitch_deg(is_sleeping, x_rot_deg),
                    body_y_rot_deg: extras.body_y_rot_deg.unwrap_or_else(|| {
                        lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, partial_tick)
                    }),
                    is_sleeping,
                    sleeping_direction: bed_orientation(game, e.sleeping_pos),
                    sleeping_eye_height: standing_eye_height(e.entity_type, e.is_baby),
                    is_baby: e.is_baby,
                    is_crouching: e.is_crouching,
                    flame: (super::flame::displays_fire(e.entity_type, e.on_fire_flag())
                        && !game.tab_list.is_spectator(e))
                    .then(|| crate::entity::living_entity_dimensions(e)),
                    elytra_rot: e.elytra.rot(partial_tick),
                    fall_flying: e.is_fall_flying.then(|| {
                        // `LivingEntity.getViewYRot` looks along the head.
                        FallFlyingPose::new(
                            e.fall_fly_ticks,
                            partial_tick,
                            (x_rot_deg, head_y_rot_deg),
                            e.prev_velocity,
                            e.velocity,
                        )
                    }),
                    walk_anim_pos: e.walk_pos(partial_tick),
                    walk_anim_speed: e.walk_speed(partial_tick),
                    entity_kind: e.entity_type,
                    player_uuid: e.player_uuid,
                    armor: e.armor.clone(),
                    variant_index: extras.variant_index,
                    overlay_tints: extras.overlay_tints,
                    overlay_variants: extras.overlay_variants,
                    is_unhappy: e.unhappy_counter > 0,
                    head_y_offset: extras.head_y_offset,
                    head_x_rot_deg_override: extras.head_x_rot_deg_override,
                    // `CreakingRenderer.extractRenderState`'s tearing-down
                    // overrides, which leave any other mob's alone.
                    has_red_overlay: e
                        .creaking
                        .render_red_overlay(has_red_overlay(e.hurt_time, e.death_time)),
                    rowing_time_left: e.boat_sim.rowing_time(0, partial_tick),
                    rowing_time_right: e.boat_sim.rowing_time(1, partial_tick),
                    death_time: e
                        .creaking
                        .render_death_time(render_death_time(e.death_time, partial_tick)),
                    aggressive: e.aggressive,
                    flap: extras.flap,
                    flap_speed: extras.flap_speed,
                    is_creepy: e.is_creepy,
                    // `isShaking`: `StriderRenderer` adds `isSuffocating`,
                    // `HoglinRenderer` and `PiglinRenderer` `isConverting`.
                    is_converting: e.is_converting
                        || e.is_suffocating
                        || e.is_zombifying(game.environment.piglins_zombify),
                    main_hand: main_hand_kind(e),
                    held_items: held_items(e),
                    nose_wobble_speed: extras.nose_wobble_speed,
                    is_sitting: e.is_sitting,
                    is_passenger: passengers.contains(&entity_id),
                    is_sprinting: e.is_sprinting,
                    is_angry: extras.is_angry,
                    tail_angle: extras.tail_angle,
                    head_roll_angle: extras.head_roll_angle,
                    shake_anim: extras.shake_anim,
                    lie_down_amount: extras.lie_down_amount,
                    lie_down_amount_tail: extras.lie_down_amount_tail,
                    relax_state_one_amount: extras.relax_state_one_amount,
                    hop_elapsed_secs: extras.hop_elapsed_secs,
                    base_tint: extras.base_tint.unwrap_or(WHITE_TINT),
                    eat_anim: extras.eat_anim,
                    stand_anim: extras.stand_anim,
                    feeding_anim: extras.feeding_anim,
                    animate_tail: extras.animate_tail,
                    is_in_water: e.is_in_water,
                    tentacle_angle: extras.tentacle_angle,
                    squish: extras.squish,
                    bat_resting: e.bat_resting,
                    bat_elapsed_secs: extras.bat_elapsed_secs,
                    sniffer: extras.sniffer,
                    allay: extras.allay,
                    copper_golem: extras.copper_golem,
                    llama_decor: extras.llama_decor,
                    happy_ghast_harness: extras.happy_ghast_harness,
                    happy_ghast: extras.happy_ghast,
                    saddle: extras.saddle,
                    is_ridden: e.is_vehicle,
                    bee: extras.bee,
                    fox: extras.fox,
                    axolotl: extras.axolotl,
                    panda: extras.panda,
                    armadillo: extras.armadillo,
                    goat: extras.goat,
                    ender_dragon: extras.ender_dragon,
                    wither: extras.wither,
                    parrot: extras.parrot,
                    dolphin_moving: extras.dolphin_moving,
                    turtle: extras.turtle,
                    piglin: extras.piglin,
                    illager: extras.illager,
                    ravager: extras.ravager,
                    guardian: guardian_anims(e, partial_tick, game, camera_eye),
                    creaking: extras.creaking,
                    warden: extras.warden,
                    breeze: extras.breeze,
                    shulker: extras.shulker,
                    arrow_shake: 0.0,
                    bite_progress: 0.0,
                    crystal_shows_bottom: true,
                    crystal_beam: e.ender_dragon.nearest_crystal.map(|crystal| {
                        super::end_crystal::dragon_beam(
                            *interp_pos,
                            &crystal,
                            &game.non_living_store,
                            partial_tick,
                        )
                    }),
                    armor_stand: extras.armor_stand,
                    golem_attack_ticks: extras.golem_attack_ticks,
                    golem_offer_flower_ticks: extras.golem_offer_flower_ticks,
                    body_transform: extras.body_transform,
                    gui_pose: None,
                    white_overlay_progress: extras.white_overlay_progress,
                    layer_block: layer_block(e, game.block_registry.block_state_table()),
                    age_in_ticks: e.age_in_ticks as f32 + partial_tick,
                    attack_time: e.swing_progress(partial_tick),
                    // `EnderDragonRenderer.affectedByCulling`, and a guardian's
                    // beam drawing off screen
                    // (`GuardianRenderer.shouldRender`).
                    skip_cull: e.entity_type == EntityKind::EnderDragon
                        || e.guardian.attack_target != 0,
                    shadow: ShadowCaster {
                        position: *interp_pos,
                        offset: extras.render_offset,
                        radius,
                        strength,
                    },
                };
                if e.entity_type == EntityKind::Illusioner && e.is_invisible {
                    let [first, rest @ ..] =
                        crate::app::illusioner::images(&info, e.illusioner.offsets(partial_tick));
                    images.extend(rest);
                    return first;
                }
                info
            })
            .collect::<Vec<_>>();
        renders.extend(images);
        renders
    };

    // Vanilla only extracts the local player while it's the camera entity;
    // Iris's shadow pass draws it in first person too.
    let finished = game.player.death_animation_finished();
    let shown = should_render_local_player(
        benchmark_running,
        gfx.renderer.is_first_person(),
        game.player.is_sleeping(),
        finished,
    );
    if game.camera_entity.is_none() && (shown || !benchmark_running && !finished && !spectating) {
        let interp_pos = game
            .player
            .prev_position
            .lerp(game.player.position, partial_tick as f64);

        let interp_y_rot_deg = lerp_angle(
            game.player.prev_look_dir.y_rot_deg(),
            game.player.look_dir.y_rot_deg(),
            partial_tick,
        );
        let interp_body_y_rot_deg = lerp_angle(
            game.player.prev_body_y_rot,
            game.player.body_y_rot,
            partial_tick,
        );

        let (radius, strength) =
            crate::entity::shadow::of_player(&game.player.attributes, game.player.invisible);
        entity_renders.push(EntityRenderInfo {
            position: interp_pos,
            skin_parts: game.player.skin_parts,
            head_y_rot_deg: interp_y_rot_deg,
            head_x_rot_deg: sleeping_head_pitch_deg(
                game.player.is_sleeping(),
                gfx.renderer.camera_look_dir().x_rot_deg(),
            ),
            body_y_rot_deg: interp_body_y_rot_deg,
            is_sleeping: game.player.is_sleeping(),
            sleeping_direction,
            sleeping_eye_height: crate::player::STANDING_EYE_HEIGHT,
            is_passenger: game.riding_vehicle_id.is_some(),
            is_crouching: game.player.crouching && (!game.dead || game.player.death_time > 0),
            elytra_rot: game.player.elytra.rot(partial_tick),
            fall_flying: game.player.fall_flying.then(|| {
                FallFlyingPose::new(
                    game.player.fall_fly_ticks,
                    partial_tick,
                    (
                        game.player
                            .prev_look_dir
                            .x_rot_deg()
                            .lerp(game.player.look_dir.x_rot_deg(), partial_tick),
                        interp_y_rot_deg,
                    ),
                    *game.player.prev_velocity,
                    *game.player.velocity,
                )
            }),
            walk_anim_pos: game.player_walk_pos - game.player_walk_speed * (1.0 - partial_tick),
            walk_anim_speed: (game.player_prev_walk_speed
                + (game.player_walk_speed - game.player_prev_walk_speed) * partial_tick)
                .min(1.0),
            entity_kind: EntityKind::Player,
            player_uuid: Some(core.user.uuid),
            outline_color: outline(game.player.glowing, true, &|| viewer.clone()),
            visibility: visibility(game.player.invisible, &|| viewer.clone()),
            pack_shadow: if spectating {
                PackShadow::Spectator
            } else if shown {
                PackShadow::Player
            } else {
                PackShadow::FirstPersonPlayer
            },
            light: player_light,
            flame: (shown
                && !spectating
                && super::flame::displays_fire(EntityKind::Player, game.player.on_fire))
            .then(|| {
                let bounds = game.player.bounding_box();
                let size = bounds.max - bounds.min;
                crate::entity::dimensions::EntityDimensions::scalable(size.x as f32, size.y as f32)
            }),
            armor: armor_render_infos(game.player.inventory.armor_slots()),
            has_red_overlay: has_red_overlay(game.player.hurt_time, game.player.death_time),
            death_time: render_death_time(game.player.death_time, partial_tick),
            skip_cull: true,
            // Players drop their render offset before the shadow.
            shadow: ShadowCaster {
                position: *interp_pos,
                radius,
                strength,
                ..Default::default()
            },
            ..Default::default()
        });
    }

    let clock_partial_tick = sky_partial_tick(core);
    let min_y = game.chunk_store.min_y();
    // `ClientLevelData.getHorizonHeight`.
    let horizon = if game.flat { f64::from(min_y) } else { 63.0 };
    let sky = crate::renderer::SkyState {
        partial_tick: clock_partial_tick,
        attributes: game.environment_probe.at(clock_partial_tick),
        skybox: game.environment.skybox,
        void_darkness: crate::renderer::fog::void_darkness(
            gfx.renderer.camera_render_position().y,
            min_y,
            game.flat,
        ),
        // `Entity.getEyePosition(partialTicks)`: the position between ticks,
        // the eye height as of now.
        dark_disc: game
            .player
            .prev_position
            .y
            .lerp(game.player.position.y, f64::from(partial_tick))
            + f64::from(game.player.eye_height)
            < horizon
            && !game.player.eyes_in_water,
        cardinal_light: game.cardinal_light,
        ..game.sky_state.clone()
    };
    if game.show_chunk_borders {
        gfx.renderer.update_chunk_borders(
            game.chunk_store.min_y(),
            game.chunk_store.min_y() + game.chunk_store.height() as i32,
        );
    }

    let mut item_renders = if benchmark_running {
        Vec::new()
    } else {
        let (camera, anchor) = (
            *gfx.renderer.camera_pivot_position(),
            gfx.renderer.camera_anchor(),
        );
        build_item_render_infos(
            &game.item_entity_store,
            &world_light,
            &mut gfx.renderer,
            camera,
            anchor,
            partial_tick,
            |item| {
                outline(item.is_glowing, false, &|| {
                    scoreboard_name(&game.tab_list, item.uuid, None)
                })
            },
        )
    };

    if !benchmark_running {
        let (eye, anchor) = (
            gfx.renderer.camera_render_position(),
            gfx.renderer.camera_anchor(),
        );
        item_renders.extend(vault_item_render_infos(
            game,
            &world_light,
            &mut gfx.renderer,
            eye,
            anchor,
            partial_tick,
        ));
    }

    let mut moving_block_renders =
        moving_block_renders(game, gfx.renderer.camera_render_position(), partial_tick);

    let flames =
        super::flame::Flames::new(gfx.renderer.uv_map(), gfx.renderer.camera_orientation());
    let effective_rd = if game.server_render_distance > 0 {
        core.menu
            .options
            .render_distance
            .min(game.server_render_distance)
    } else {
        core.menu.options.render_distance
    };
    let non_living = if benchmark_running {
        super::non_living::NonLivingRenders::default()
    } else {
        let frame = super::non_living::Frame {
            world_light: &world_light,
            camera: gfx.renderer.camera_render_position(),
            frustum: gfx.renderer.frustum_planes(),
            anchor: gfx.renderer.camera_anchor(),
            orientation: gfx.renderer.camera_orientation(),
            camera_rot: gfx.renderer.camera_rotation_deg(),
            partial: partial_tick,
            view_scale: super::non_living::view_scale(effective_rd),
            flames,
            block_render: game.block_registry.render_view(),
            mesh_dispatcher: &game.mesh_dispatcher,
            outline: &|glowing, uuid| {
                outline(glowing, false, &|| {
                    scoreboard_name(&game.tab_list, uuid, None)
                })
            },
        };
        super::non_living::build(&game.non_living_store, &mut gfx.renderer, &frame)
    };
    entity_renders.extend(non_living.entities);
    if !benchmark_running {
        entity_renders.extend(spawner_renders(
            game,
            &world_light,
            partial_tick,
            gfx.renderer.camera_render_position(),
        ));
    }
    item_renders.extend(non_living.items);
    moving_block_renders.extend(non_living.moving_blocks);
    let mut custom_quads = non_living.quads;
    gfx.renderer.set_text_displays(non_living.text_displays);
    let anchor = gfx.renderer.camera_anchor();
    for info in &entity_renders {
        let relative = (*info.position - anchor).as_vec3();
        if let Some(size) = info.flame {
            flames.push(&mut custom_quads, relative, size, info.light);
        }
        if let Some(beam) = info.guardian.beam {
            super::guardian_beam::push_beam(&mut custom_quads, relative, beam);
        }
        if let Some((start, delta)) = info.crystal_beam {
            super::end_crystal::push_beam(
                &mut custom_quads,
                relative + start,
                delta,
                info.age_in_ticks,
                info.light,
            );
        }
    }
    let effective_rd = if game.server_render_distance > 0 {
        core.menu
            .options
            .render_distance
            .min(game.server_render_distance)
    } else {
        core.menu.options.render_distance
    };
    if !benchmark_running {
        super::leash::push_ropes(
            &mut custom_quads,
            &super::leash::View {
                game,
                world_light: &world_light,
                partial: partial_tick,
                main_hand_right: core.menu.main_hand_right(),
                first_person: gfx.renderer.is_first_person(),
                camera: gfx.renderer.camera_render_position(),
                frustum: gfx.renderer.frustum_planes(),
                anchor,
                render_distance: effective_rd,
            },
        );
    }
    let mut shadow_casters = if core.menu.options.entity_shadows && !benchmark_running {
        shadow_casters(
            &entity_renders,
            &game.item_entity_store,
            *gfx.renderer.camera_pivot_position(),
            partial_tick,
        )
    } else {
        Vec::new()
    };
    if core.menu.options.entity_shadows {
        shadow_casters.extend(non_living.shadows);
    }

    // `BlockEntityRenderer.shouldRender` at the default view distance, 64.
    let sign_renders: Vec<SignRenderInfo> = if benchmark_running {
        Vec::new()
    } else {
        let camera = gfx.renderer.camera_render_position();
        let scoping = game.interaction.is_scoping_view(&gfx.renderer);
        let viewer = game
            .spectated()
            .map_or(*game.player.position, |entity| *entity.position);
        game.chunk_store
            .block_entities
            .near(camera, 64.0)
            .filter_map(|(&pos, be)| {
                let texts = be.sign.as_deref()?;
                let center = pos.center();
                if center.distance_squared(camera) >= 64.0 * 64.0 {
                    return None;
                }
                let block = game.sign_block_at(pos)?;
                // `AbstractSignRenderer.isOutlineVisible`.
                let outline_visible = scoping || center.distance_squared(viewer) < 16.0 * 16.0;
                Some(SignRenderInfo {
                    pos,
                    block,
                    light: block_lighter::light_coords(&world_light, [pos.x, pos.y, pos.z]),
                    faces: [&texts.front, &texts.back]
                        .map(|text| SignFace::new(text, outline_visible)),
                })
            })
            .collect()
    };

    // Vanilla `BlockEntityRenderer.shouldRender` keeps those within their
    // view distance of the camera, and `LevelExtractor` takes them from
    // compiled sections; of those, the camera's pass draws the ones in
    // sections it sees, faded in to 0.3, and the shadow pass all of them.
    // `None` for one left out, else whether the camera sees it.
    let eye = gfx.renderer.camera_render_position();
    let min_section_y = game.chunk_store.min_y() >> 4;
    let block_entity_shown = |pos: &BlockPos, view_distance: f64| {
        if pos.center().distance_squared(eye) >= view_distance * view_distance {
            return None;
        }
        let column = ChunkPos::new(pos.x >> 4, pos.z >> 4);
        let section = (pos.y >> 4) - min_section_y;
        game.compiled
            .get(&column)
            .is_some_and(|mask| mask & section_bit(section) != 0)
            .then(|| {
                gfx.renderer
                    .chunk_section_shows_block_entities(column, section)
            })
    };
    let mut head_owners = Vec::new();
    let (block_entity_renders, camera_block_entities) = if benchmark_running {
        (Vec::new(), 0)
    } else {
        let mut renders: Vec<(bool, crate::renderer::BlockEntityRenderInfo)> = game
            .chunk_store
            .block_entities
            .near(eye, 64.0)
            .filter_map(|(pos, be)| {
                let camera = block_entity_shown(pos, 64.0)?;
                let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
                let block_state_data = game.block_registry.block_state_data(state);
                let id = block_state_data.id();
                // A predicted break leaves a stale entry until the server
                // confirms; don't render entries whose block is gone.
                if !crate::world::block_entity::is_block_entity_block(id) {
                    return None;
                }
                let has_block_model = game.block_registry.render_view().has_block_model(state);
                if !crate::world::block_entity::drawn_by_pipeline(be.kind, has_block_model) {
                    return None;
                }
                let props = block_state_data.properties();
                let banner = crate::world::block_entity::BannerBlock::of(id, props);
                let skull = crate::world::block_entity::SkullBlock::of(id, props);
                let head_skin = skull
                    .filter(|skull| skull.kind == SkullKind::Player)
                    .and(be.owner.as_ref())
                    .and_then(|owner| {
                        head_owners.push(owner);
                        owner
                            .skin_keys()
                            .find(|key| gfx.renderer.has_block_entity_head_skin(key))
                    });
                let banner_render = |banner: crate::world::block_entity::BannerBlock,
                                     be: &crate::world::block_entity::StoredBlockEntity,
                                     pos: BlockPos| {
                    let layer = |asset_id, color| (asset_id, dye_color_tint(color));
                    let patterns =
                        crate::world::block_entity::banner_layers(&be.nbt, &game.registries)
                            .into_iter()
                            .map(|pattern| layer(pattern.asset_id, pattern.color));
                    crate::renderer::pipelines::block_entity::BannerRender {
                        phase: crate::world::block_entity::banner_phase(
                            pos,
                            game.sky_state.game_time as i64,
                            partial_tick,
                        ),
                        layers: std::iter::once(layer(
                            crate::renderer::pipelines::block_entity::BANNER_PATTERN_BASE.into(),
                            banner.color,
                        ))
                        .chain(patterns)
                        .collect(),
                    }
                };
                let variant = block_entity::variant_for_block(be.kind, id, props);
                let yaw = block_entity::yaw_for_block(be.kind, props);
                let openness_at = |p: &BlockPos| {
                    game.block_entity_anim
                        .container(p)
                        .map(|a| a.openness(partial_tick))
                        .unwrap_or(0.0)
                };
                let light_at =
                    |p: &BlockPos| block_lighter::light_coords(&world_light, [p.x, p.y, p.z]);
                let mut lid_open = openness_at(pos);
                let mut light = light_at(pos);
                // A double chest's lids follow the max openness of both halves
                // (vanilla opennessCombiner), and its light the max of both
                // (`BrightnessCombiner`); the open block event only arrives at
                // the interacted half's position.
                if matches!(
                    be.kind,
                    BlockEntityKind::Chest | BlockEntityKind::TrappedChest
                ) && let Some((dx, dz)) = block_entity::chest_partner_offset(
                    props.get("facing").unwrap_or("north"),
                    props.get("type").unwrap_or("single"),
                ) {
                    let partner = BlockPos::new(pos.x + dx, pos.y, pos.z + dz);
                    lid_open = lid_open.max(openness_at(&partner));
                    light = light.max(light_at(&partner));
                }
                Some((
                    camera,
                    crate::renderer::BlockEntityRenderInfo {
                        pos: *pos,
                        kind: be.kind,
                        yaw,
                        variant,
                        lid_open,
                        light,
                        placement: crate::world::block_entity::SignBlock::of(id, props)
                            .map(|sign| (sign.model_index(), sign.body_transformation()))
                            .or_else(|| {
                                banner.map(|banner| (banner.model_index(), banner.transformation()))
                            })
                            .or_else(|| {
                                skull.map(|skull| (skull.kind.index(), skull.transformation()))
                            })
                            .or_else(|| {
                                (be.kind == BlockEntityKind::DecoratedPot)
                                    .then(|| {
                                        decorated_pot_transformation(
                                            props,
                                            be.pot_wobble.and_then(|wobble| {
                                                wobble.angle(
                                                    game.sky_state.game_time as i64,
                                                    partial_tick,
                                                )
                                            }),
                                        )
                                    })
                                    .flatten()
                                    .map(|transformation| (0, transformation))
                            }),
                        banner: banner.map(|banner| banner_render(banner, be, *pos)),
                        conduit: be.conduit.as_ref().map(|conduit| {
                            crate::renderer::ConduitRender {
                                is_active: conduit.is_active,
                                active_rotation: conduit.active_rotation(if conduit.is_active {
                                    partial_tick
                                } else {
                                    0.0
                                }),
                                anim_time: conduit.tick_count as f32 + partial_tick,
                                tick_count: conduit.tick_count,
                                is_hunting: conduit.is_hunting,
                                camera_orientation: gfx.renderer.camera_orientation(),
                            }
                        }),
                        pot: (be.kind == BlockEntityKind::DecoratedPot).then(|| {
                            let [back, left, right, front] =
                                decorated_pot_patterns(&be.nbt, &game.registries);
                            PotRender {
                                sides: [front, back, left, right],
                            }
                        }),
                        skull_animation: skull
                            .and(be.skull)
                            .map(|animation| animation.value(partial_tick)),
                        head_skin,
                        bell_rotation: be.bell.map(|bell| bell.rotation(partial_tick)),
                    },
                ))
            })
            .collect();
        renders.sort_by_key(|&(camera, _)| !camera);
        let camera_len = renders.iter().filter(|&&(camera, _)| camera).count();
        (
            renders.into_iter().map(|(_, render)| render).collect(),
            camera_len,
        )
    };
    for owner in head_owners {
        core.request_head(owner);
    }
    if !benchmark_running {
        for (pos, be) in game.chunk_store.block_entities.near(eye, 256.0) {
            let Some(view_distance) = super::end_portal::view_distance(be.kind) else {
                continue;
            };
            if block_entity_shown(pos, view_distance) != Some(true) {
                continue;
            }
            let state_at = |pos: BlockPos| {
                let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
                game.block_registry.block_state_data(state)
            };
            let block = state_at(*pos);
            if !crate::world::block_entity::is_block_entity_block(block.id()) {
                continue;
            }
            let origin = (pos.corner() - anchor).as_vec3();
            if let Some(gateway) = &be.gateway {
                super::end_portal::push_gateway_beam(
                    &mut custom_quads,
                    gateway,
                    origin,
                    partial_tick,
                    game.sky_state.game_time,
                    game.chunk_store.min_y() + game.chunk_store.height() as i32 - 1,
                );
            }
            super::end_portal::push_quads(&mut custom_quads, be.kind, origin, |direction| {
                let [dx, dy, dz] = direction.offset();
                let neighbour = state_at(BlockPos::new(pos.x + dx, pos.y + dy, pos.z + dz));
                crate::renderer::chunk::mesher::should_render_face(block, neighbour, direction)
            });
        }
        push_beacon_beams(
            &mut custom_quads,
            game,
            eye,
            anchor,
            effective_rd,
            partial_tick,
        );
    }
    gfx.renderer.set_custom_geometry(
        custom_quads,
        ((game.sky_state.game_time % 24000) as f32 + partial_tick) / 24000.0,
    );

    let weather_columns = if benchmark_running {
        Vec::new()
    } else {
        build_weather_columns(
            &world_light,
            &game.biome_climate,
            gfx.renderer.camera_render_position(),
            sky.rain(),
        )
    };

    if game.deterministic {
        game.particle_store.clear();
    }
    // Benchmarks and deterministic tests draw neither particles nor clouds.
    let no_ambience = benchmark_running || game.deterministic;
    let particle_quads = if no_ambience {
        Vec::new()
    } else {
        game.particle_store
            .extract(partial_tick, gfx.renderer.camera_anchor(), &world_light)
    };

    // `EntityRenderer.extractNameTags` with the living renderers'
    // `shouldShowName`.
    // TODO: an entity carrying passengers hides its name (Pomme doesn't link
    // passengers yet), the below-name score (`belowNameDisplay`), custom
    // names on entities that aren't living, and an armor stand set to show a
    // name it doesn't have (its type name).
    let nameplate_renders = if benchmark_running {
        Vec::new()
    } else {
        let target = match game.interaction.target {
            Some(crate::player::interaction::HitResult::Entity(e)) => Some(e.entity_id),
            _ => None,
        };
        let camera = gfx.renderer.camera_render_position();
        let mut list = Vec::new();
        for (&entity_id, entity) in &game.entity_store.living {
            // The camera entity never shows its own name.
            if entity.player_uuid == Some(core.user.uuid) {
                continue;
            }
            let name = entity.scoreboard_name(&game.tab_list);
            // `ArmorStandRenderer.shouldShowName`: exactly when its name is
            // set to show, with no crosshair, invisibility or team rule.
            let stand = entity.entity_type == EntityKind::ArmorStand;
            // `getDisplayName`: a player's account name, or a mob's custom
            // name when it shows it or is under the crosshair.
            let spans = match entity.player_uuid {
                Some(_) => game.scoreboard.line(&name, None),
                None => match &entity.custom_name_spans {
                    Some(custom)
                        if entity.custom_name_visible || !stand && target == Some(entity_id) =>
                    {
                        game.scoreboard.line(&name, Some(custom))
                    }
                    _ => continue,
                },
            };
            let dist_sq = (*entity.position - camera).length_squared();
            if dist_sq >= 64.0 * 64.0 || entity.is_crouching && dist_sq >= 32.0 * 32.0 {
                continue;
            }
            if !stand {
                let visible = !entity.is_invisible
                    || spectating
                    || game.scoreboard.sees_friendly_invisible(&viewer, &name);
                let shown = game
                    .scoreboard
                    .name_tag_shown(&viewer, &name, visible)
                    .unwrap_or(!game.hide_gui && visible);
                if !shown {
                    continue;
                }
            }
            let position = entity
                .prev_position
                .lerp(entity.position, partial_tick as f64)
                + entity_extras(
                    entity_id,
                    entity,
                    partial_tick,
                    game.sky_state.game_time as i64,
                    game.recipe_book.item_tags(),
                )
                    .render_offset
                // `submitNameTag` lifts the tag half a block over its anchor.
                + glam::DVec3::Y * (f64::from(entity.name_tag_height()) + 0.5);
            list.push(crate::renderer::pipelines::nameplate::NameplateRenderInfo {
                position: *position,
                spans,
                discrete: entity.is_crouching,
                light: entity_light(
                    &world_light,
                    entity.entity_type,
                    entity.eye_position(partial_tick),
                    entity.on_fire_flag(),
                    entity.dark_ticks,
                ),
            });
        }
        list
    };
    // Off without sky light (see `renderer::distant`'s TODO) or under a
    // shader pack; capturing stops with it.
    let distant_terrain = if game.light_engine.has_sky() && gfx.renderer.distant_terrain_path() {
        core.menu.options.distant_terrain
    } else {
        0
    };
    if game.distant.set_view(
        &game.dimension,
        game.player.position.x,
        game.player.position.z,
        distant_terrain,
    ) {
        for pos in game.chunk_store.loaded_positions() {
            game.keep_column(pos);
        }
    }
    gfx.renderer
        .set_distant_view((distant_terrain > 0).then(|| DistantView {
            dimension: game.dimension.as_str().into(),
            min_y: game.chunk_store.min_y(),
            height: game.chunk_store.height() as i32,
            radius: f64::from(distant_terrain * 16),
        }));
    let inventory = &game.player.inventory;
    let main_stack = &inventory.hotbar_slots()[core.input.selected_slot() as usize];
    let shown_hands = game
        .interaction
        .hands_to_render(main_stack.as_present(), inventory.offhand().as_present());
    let held_items = if benchmark_running {
        [None, None]
    } else {
        [held_stack(main_stack), held_stack(inventory.offhand())]
    };
    // Recompute after this frame's state changes (a finished benchmark releases
    // the cursor mid-frame), so the renderer doesn't re-hide it from a stale
    // value.
    let hide_cursor = game.input_live() && !game.dead && core.input.is_cursor_captured();
    let shader_pack = core
        .menu
        .options
        .shader_pack
        .as_ref()
        .map(|name| core.menu.shader_packs_dir.join(name));
    if shader_pack.is_some() {
        gfx.renderer.set_pack_world(pack_world(game));
    }
    if let Err(e) = gfx.renderer.set_shader_pack(shader_pack.as_deref()) {
        tracing::error!(
            "Shader pack {}: {e}",
            shader_pack.unwrap_or_default().display()
        );
    }
    let block_ids = gfx.renderer.pack_block_ids();
    if !game.mesh_dispatcher.meshes_for(block_ids.as_ref()) {
        // TODO: rebuild after a datapack reload replaces the block tags.
        let pack = block_ids.map(|ids| {
            Arc::new(crate::shaderpack::block_ids::PackBlockIds::new(
                ids,
                game.block_registry.block_state_table(),
                game.block_registry.tags(),
            ))
        });
        game.mesh_dispatcher = game.mesh_dispatcher.with_pack(pack);
        gfx.renderer
            .set_terrain_format(game.mesh_dispatcher.format());
        game.rebuild_meshes();
    }
    gfx.renderer.set_skin_parts(game.player.skin_parts);
    gfx.renderer.sync_map_atlas(&elements, &game.maps);
    if let Err(e) = gfx.renderer.render_world(
        game.block_registry.render_view(),
        &gfx.window,
        hide_cursor,
        elements,
        swing_progress,
        use_anim,
        held_items,
        HANDS.map(|hand| game.interaction.item_use(hand)),
        core.menu.main_hand_right(),
        player_light,
        shown_hands,
        game.scoreboard.member_team_color(&core.user.username),
        renders_first_person_hand(game),
        destroy_info,
        block_outline,
        game.show_chunk_borders,
        sky,
        ShadowScene {
            casters: &shadow_casters,
            chunks: &game.chunk_store,
            block_state_table: game.block_registry.block_state_table(),
            sky_darken: game.sky_darken(),
            ambient_light: game.ambient_light,
        },
        &moving_block_renders,
        &entity_renders,
        &item_renders,
        crate::renderer::BlockEntityList {
            items: &block_entity_renders,
            camera_len: camera_block_entities,
        },
        &particle_quads,
        &nameplate_renders,
        &sign_renders,
        &weather_columns,
        &game.world_border.render_state(sky_partial_tick(core)),
        if no_ambience {
            crate::renderer::CloudMode::Off
        } else {
            core.menu.options.cloud_mode
        },
        effective_rd,
        distant_terrain,
        player_preview,
        book_preview,
        entity_preview,
        game.player.eyes_in_water,
    ) {
        tracing::error!("Render error: {e}");
    }
    // Whole-frame wall time (incl. render), read next frame to align with
    // `raw_dt`.
    game.last_update_phases.update_ms = frame_start.elapsed().as_secs_f32() * 1000.0;

    // Vanilla `onClose`: `closeContainer`, then `onStopHovering`.
    let stop_hovering = close_inventory
        .then(|| game.bundle_hovered.filter(|(_, _, bundle)| *bundle))
        .flatten();
    if close_inventory {
        game.close_menu();
        game.close_creative_inventory();
        core.apply_cursor_grab(&gfx.window, Some(game));
    }

    // Tell the server when a container menu closes so it returns/drops the
    // cursor stack (and a crafting grid's contents).
    let open_menu = game.open_menu_id();
    if let Some(prev) = game.container_was_open
        && open_menu != Some(prev)
    {
        tracing::info!("Closed menu {prev}");
        connection
            .packet_tx
            .send(GamePacket::ContainerClose { container_id: prev });
    }
    game.container_was_open = open_menu;
    if let Some((_, slot, _)) = stop_hovering {
        send_bundle_selection(&connection.packet_tx, slot, crate::ui::bundle::NO_SELECTION);
    }

    match death_action {
        DeathAction::Respawn => {
            game.death_confirm = false;
            core.send_respawn(connection, game);
        }
        DeathAction::TitleScreen => {
            return GameUpdateResult::ExitToTitle;
        }
        DeathAction::ShowConfirm => {
            game.death_confirm = true;
            game.death_confirm_ticks = 0;
        }
        DeathAction::None => {}
    }

    match pause_action {
        PauseAction::Resume => {
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::Options => {
            // TODO: back from these options, the pause menu ignores Escape and
            // clicks (tests/ingame/ui/menu_blur.toml stops before it).
            core.menu.open_options(&core.input.key_bindings);
            game.options_from_game = true;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::Disconnect => {
            return GameUpdateResult::ManualDisconnect;
        }
        PauseAction::OpenBenchmark => {
            game.pause_screen = PauseScreen::Benchmark;
        }
        PauseAction::OpenChunkLoader => {
            game.pause_screen = PauseScreen::ChunkLoader;
        }
        PauseAction::Back => {
            game.pause_screen = match game.pause_screen {
                PauseScreen::ChunkLoader => PauseScreen::Benchmark,
                _ => PauseScreen::Main,
            };
        }
        PauseAction::StartFpsBenchmark => {
            game.benchmark = Some(Benchmark::new(
                gfx.renderer.gpu_name(),
                gfx.renderer.screen_width(),
                gfx.renderer.screen_height(),
                core.menu.options.render_distance,
            ));
            game.benchmark_result = None;
            game.pause_screen = PauseScreen::Main;
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::StartChunkLoad(rd) => {
            start_chunk_load(core, gfx, connection, game, rd);
            game.pause_screen = PauseScreen::Main;
            game.paused = false;
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
        PauseAction::ReportBugs => {
            crate::util::open_url("https://github.com/PommeMC/Client/issues");
        }
        PauseAction::None => {}
    }

    // Vanilla `Options.broadcastOptions`.
    let (chat_options, skin_options) = (core.menu.options.chat_options, core.menu.skin_options());
    if core.menu.take_options_saved()
        && game.client_information_outdated(
            core.menu.options.render_distance,
            chat_options,
            skin_options,
        )
    {
        game.sync_client_information(
            connection,
            core.menu.options.render_distance,
            chat_options,
            skin_options,
        );
    }
    if game.options_from_game {
        crate::ui::menu::apply_resource_pack_options(core, &mut gfx.renderer, Some(game));
        core.apply_font_options(&mut gfx.renderer);
        if !core.menu.is_options_screen() {
            game.options_from_game = false;
            // Chat Settings opened from chat return to it, unpaused.
            let to_chat = game.chat.return_from_settings(game.command_tree.as_deref());
            game.paused = !to_chat && !std::mem::take(&mut game.options_close_to_game);
            core.apply_cursor_grab(&gfx.window, Some(game));
        }
    }

    GameUpdateResult::None
}

fn stack_render_count(count: i32) -> usize {
    if count <= 1 {
        1
    } else if count <= 16 {
        2
    } else if count <= 32 {
        3
    } else if count <= 48 {
        4
    } else {
        5
    }
}

/// Builds the rain/snow columns in a square around the camera (vanilla
/// WeatherEffectRenderer.extractRenderState). Returns empty when it is not
/// raining or when no precipitation biomes are nearby.
fn build_weather_columns(
    world_light: &WorldLight,
    biome_climate: &HashMap<u32, BiomeClimate>,
    cam: glam::DVec3,
    rain: f32,
) -> Vec<crate::renderer::WeatherColumn> {
    use crate::renderer::WeatherColumn;
    use crate::renderer::pipelines::weather::{Precip, WEATHER_RADIUS, precipitation_for};

    if rain <= 0.0 {
        return Vec::new();
    }

    let chunk_store = world_light.chunks;
    let cam_x = cam.x.floor() as i32;
    let cam_y = cam.y.floor() as i32;
    let cam_z = cam.z.floor() as i32;

    let mut columns = Vec::new();
    for dz in -WEATHER_RADIUS..=WEATHER_RADIUS {
        for dx in -WEATHER_RADIUS..=WEATHER_RADIUS {
            let wx = cam_x + dx;
            let wz = cam_z + dz;
            let terrain = chunk_store.motion_blocking_height(wx, wz);
            let y0 = (cam_y - WEATHER_RADIUS).max(terrain);
            let y1 = (cam_y + WEATHER_RADIUS).max(terrain);
            if y1 - y0 == 0 {
                continue;
            }
            let climate = biome_climate
                .get(&chunk_store.biome_id(wx, cam_y, wz))
                .copied()
                .unwrap_or_default();
            let precip = precipitation_for(&climate, cam_y);
            if precip == Precip::None {
                continue;
            }
            let light = block_lighter::light_coords(world_light, [wx, cam_y.max(terrain), wz]);
            columns.push(WeatherColumn {
                x: wx,
                z: wz,
                bottom_y: y0 as f32,
                top_y: y1 as f32,
                precip,
                light,
            });
        }
    }
    columns
}

fn item_stack_seed(item_id: u32, damage: i32) -> i64 {
    (item_id as i32).wrapping_add(damage) as i64
}

fn transform_item_bounds(
    min: glam::Vec3,
    max: glam::Vec3,
    transform: glam::Mat4,
) -> (glam::Vec3, glam::Vec3) {
    let mut out_min = glam::Vec3::splat(f32::INFINITY);
    let mut out_max = glam::Vec3::splat(f32::NEG_INFINITY);
    for x in [min.x, max.x] {
        for y in [min.y, max.y] {
            for z in [min.z, max.z] {
                let point = transform.transform_point3(glam::Vec3::new(x, y, z));
                out_min = out_min.min(point);
                out_max = out_max.max(point);
            }
        }
    }
    (out_min, out_max)
}

#[cfg(test)]
mod dropped_item_tests {
    use pomme_registry::builtin::EntityKind;

    use super::{
        hand_visible, item_stack_seed, should_render_local_player, sleeping_head_pitch_deg,
        standing_eye_height, transform_item_bounds,
    };

    #[test]
    fn dropped_item_scatter_seed_includes_damage() {
        assert_eq!(item_stack_seed(42, 0), 42);
        assert_eq!(item_stack_seed(42, 7), 49);
        assert_eq!(item_stack_seed(u32::MAX, 2), 1);
    }

    #[test]
    fn sleeping_head_pitch_is_zero_like_vanilla_living_entity_tick() {
        assert_eq!(sleeping_head_pitch_deg(true, -43.0), 0.0);
        assert_eq!(sleeping_head_pitch_deg(true, 61.5), 0.0);
        assert_eq!(sleeping_head_pitch_deg(false, -17.25), -17.25);
    }

    #[test]
    fn first_person_sleeping_player_remains_rendered_like_vanilla() {
        assert!(!should_render_local_player(false, true, false, false));
        assert!(should_render_local_player(false, true, true, false));
        assert!(should_render_local_player(false, false, false, false));
        assert!(!should_render_local_player(true, false, true, false));
        assert!(!should_render_local_player(false, false, true, true));
    }

    #[test]
    fn hand_hides_asleep_with_f1_and_in_spectator() {
        assert!(hand_visible(false, false, 0));
        assert!(hand_visible(false, false, 1));
        assert!(!hand_visible(true, false, 0));
        assert!(!hand_visible(false, true, 0));
        assert!(!hand_visible(false, false, 3));
    }

    #[test]
    fn villager_sleeping_eye_height_uses_explicit_baby_dimensions() {
        assert_eq!(standing_eye_height(EntityKind::Villager, false), 1.62);
        assert_eq!(standing_eye_height(EntityKind::Villager, true), 0.63);
    }

    #[test]
    fn transformed_bounds_follow_ground_display_transform() {
        let transform = glam::Mat4::from_translation(glam::Vec3::new(0.0, 3.0 / 16.0, 0.0))
            * glam::Mat4::from_scale(glam::Vec3::splat(0.5));
        let (min, max) =
            transform_item_bounds(glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5), transform);

        assert!((min - glam::Vec3::new(-0.25, -0.0625, -0.25)).length() < 1.0e-6);
        assert!((max - glam::Vec3::new(0.25, 0.4375, 0.25)).length() < 1.0e-6);
    }
}

/// `LightningBolt.tick`'s `setSkyFlashTime` argument.
const SKY_FLASH_TIME: i32 = 2;
/// `BlockEntityRenderer.getViewDistance`'s default.
const BLOCK_ENTITY_VIEW_DISTANCE: f64 = 64.0;

/// A dropped item, which no living entity holds.
const DROPPED_ITEM: ItemContext = ItemContext::new(DisplayContext::Ground, None);

/// A stack's item name and data, for drawing it in a hand; `None` when empty.
pub(super) fn dropped_item_geometry(
    renderer: &Renderer,
    item_name: &str,
) -> (glam::Mat4, f32, f32) {
    let mesh = renderer.item_mesh_info(item_name);
    let is_block_model = mesh
        .map(|mesh| mesh.is_block_model)
        .unwrap_or_else(|| renderer.render_assets().get_item_model(item_name).is_some());
    let fallback_transform = if is_block_model {
        crate::world::block::model::default_block_ground_transform()
    } else {
        glam::Mat4::from_scale(glam::Vec3::splat(0.5))
    };
    let ground_transform = renderer
        .render_assets()
        .get_item_ground_transform(item_name)
        .unwrap_or(fallback_transform);
    let (bounds_min, bounds_max) = mesh
        .map(|mesh| (mesh.bounds_min, mesh.bounds_max))
        .unwrap_or_else(|| {
            if is_block_model {
                (glam::Vec3::splat(-0.5), glam::Vec3::splat(0.5))
            } else {
                (
                    glam::Vec3::new(-0.5, -0.5, -1.0 / 32.0),
                    glam::Vec3::new(0.5, 0.5, 1.0 / 32.0),
                )
            }
        });
    let (min, max) = transform_item_bounds(bounds_min, bounds_max, ground_transform);
    (ground_transform, min.y, max.z - min.z)
}

/// Emits the hovering, spinning, multi-copy cluster for one dropped item,
/// shared by resting items and the pickup fly-animation. `ground_transform`
/// is the model's resolved GROUND display transform; `min_y` and `z_size` are
/// the bounds after that transform, matching `ItemStackRenderState`.
#[allow(clippy::too_many_arguments)]
fn emit_item_copies(
    infos: &mut Vec<crate::renderer::pipelines::item_entity::ItemRenderInfo>,
    render_assets: &crate::world::block::render_assets::BlockRenderAssets,
    item_name: &str,
    item_id: u32,
    damage: i32,
    count: i32,
    item_stack: Option<&pomme_item::ItemStackData>,
    anchor_rel_pos: glam::Vec3,
    age_f: f32,
    bob_offset: f32,
    ground_transform: glam::Mat4,
    min_y: f32,
    z_size: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    let bob = (age_f / 10.0 + bob_offset).sin() * 0.1 + 0.1;
    let spin = age_f / 20.0 + bob_offset;
    // hover = bob + (-modelBoundingBox.minY) + 0.0625
    let hover_y = bob - min_y + 0.0625;
    let base = glam::Mat4::from_translation(anchor_rel_pos + glam::Vec3::new(0.0, hover_y, 0.0))
        * glam::Mat4::from_rotation_y(spin);
    emit_item_cluster(
        infos,
        render_assets,
        ClusterItem {
            name: item_name,
            id: item_id,
            damage,
            count,
            stack: item_stack,
        },
        base,
        ground_transform,
        z_size,
        light,
        outline_color,
    );
}

/// The stack a cluster draws.
struct ClusterItem<'a> {
    name: &'a str,
    id: u32,
    damage: i32,
    count: i32,
    stack: Option<&'a pomme_item::ItemStackData>,
}

/// `ItemEntityRenderer.renderMultipleFromCount`: the copies of a stack under
/// `base`.
#[allow(clippy::too_many_arguments)]
fn emit_item_cluster(
    infos: &mut Vec<crate::renderer::pipelines::item_entity::ItemRenderInfo>,
    render_assets: &crate::world::block::render_assets::BlockRenderAssets,
    item: ClusterItem,
    base: glam::Mat4,
    ground_transform: glam::Mat4,
    z_size: f32,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    use crate::renderer::pipelines::item_entity::ItemRenderInfo;
    use crate::util::JavaRandom;

    let copies = stack_render_count(item.count);
    // Dropped item entities are not LivingEntity owners in vanilla, so a
    // `team` tint source falls back to the JSON default here.
    let tints: std::sync::Arc<[u32]> = render_assets
        .item_tint_palette(item.name, item.stack, None)
        .into();
    let name: std::sync::Arc<str> = item.name.into();
    let mut push = |copy_offset: glam::Mat4| {
        infos.push(ItemRenderInfo {
            item_name: name.clone(),
            outline_color,
            tints: tints.clone(),
            model_matrix: base * copy_offset * ground_transform,
            light,
            overlay: NO_OVERLAY,
        });
    };

    // ItemClusterRenderState.getSeedForItemStack: registry id + damage value.
    let mut rng = JavaRandom::new(item_stack_seed(item.id, item.damage));
    let mut jitter = |spread: f32| (rng.next_float() * 2.0 - 1.0) * spread;

    if z_size > 0.0625 {
        push(glam::Mat4::IDENTITY);
        for _ in 1..copies {
            let off = glam::Vec3::new(jitter(0.15), jitter(0.15), jitter(0.15));
            push(glam::Mat4::from_translation(off));
        }
    } else {
        let z_step = z_size * 1.5;
        let z_start = -(z_step * (copies - 1) as f32 / 2.0);
        push(glam::Mat4::from_translation(glam::Vec3::new(
            0.0, 0.0, z_start,
        )));
        for i in 1..copies {
            let z = z_start + z_step * i as f32;
            let off = glam::Vec3::new(jitter(0.15 * 0.5), jitter(0.15 * 0.5), z);
            push(glam::Mat4::from_translation(off));
        }
    }
}

/// Vanilla `PistonHeadRenderer.extractRenderState`: each moving block, meshed
/// as terrain at its offset from the moving piston's cell and lit from the
/// cell it left. A retracting piston also draws its base, extended, in place.
fn moving_block_renders(
    game: &GameState,
    camera_pos: glam::DVec3,
    partial_tick: f32,
) -> Vec<crate::renderer::chunk::moving_blocks::MovingBlockRender> {
    use crate::world::piston;
    /// Vanilla `PistonHeadRenderer.getViewDistance`.
    const VIEW_DISTANCE: f64 = 68.0;
    let blocks = game.block_registry.block_state_table();
    let mut renders = Vec::new();
    for (pos, moving) in game.block_entity_anim.pistons.iter() {
        let state = moving.moved_state;
        let data = blocks.block_state_data(state);
        let center = glam::DVec3::new(pos.x as f64, pos.y as f64, pos.z as f64) + 0.5;
        if data.is_air() || center.distance_squared(camera_pos) >= VIEW_DISTANCE * VIEW_DISTANCE {
            continue;
        }
        let origin = [pos.x, pos.y, pos.z];
        let cell = piston::relative(*pos, moving.movement_direction().opposite(), 1);
        let cell = [cell.x, cell.y, cell.z];
        let mut mesh = |state, cell, base| {
            renders.push(crate::renderer::chunk::moving_blocks::MovingBlockRender {
                origin,
                mesh: game.mesh_dispatcher.mesh_moving_block(
                    &game.chunk_store,
                    state,
                    cell,
                    cell,
                    base,
                ),
            });
        };
        let progress = moving.progress(partial_tick);
        let offset = moving.offset(partial_tick);
        if data.id() == "piston_head" && progress <= 4.0 {
            mesh(
                piston::with_short(blocks, state, progress <= 0.5),
                cell,
                offset,
            );
        } else if moving.source && !moving.extending {
            let Some(head) = piston::head_of(blocks, state, progress >= 0.5) else {
                continue;
            };
            mesh(head, cell, offset);
            let base = blocks
                .with_property(state, "extended", "true")
                .unwrap_or(state);
            mesh(base, origin, [0.0; 3]);
        } else {
            mesh(state, cell, offset);
        }
    }
    renders
}

/// Vanilla `extractShadow`'s casters: every rendered entity, and each resting
/// item entity once, at its own position rather than its bobbing copies'.
/// Items being picked up are gone in vanilla, so they cast none, and the
/// first-person player is only in the list for shader pack shadows.
fn shadow_casters(
    entities: &[EntityRenderInfo],
    items: &crate::entity::ItemEntityStore,
    camera_pos: glam::DVec3,
    partial_tick: f32,
) -> Vec<ShadowCaster> {
    let (item_radius, item_strength) = crate::entity::shadow::ITEM;
    let entities = entities
        .iter()
        .filter(|e| e.pack_shadow != PackShadow::FirstPersonPlayer)
        .map(|e| e.shadow);
    // A full-strength shadow fades out 16 blocks from the camera.
    let items = items
        .visible_items(camera_pos, 16.0)
        .into_iter()
        .map(|item| ShadowCaster {
            position: *item.prev_position.lerp(item.position, partial_tick as f64),
            radius: item_radius,
            strength: item_strength,
            ..Default::default()
        });
    entities.chain(items).collect()
}

/// Vanilla `VaultRenderer`: a vault's display item, spinning in its cage.
fn vault_item_render_infos(
    game: &GameState,
    world_light: &WorldLight,
    renderer: &mut Renderer,
    eye: glam::DVec3,
    anchor: glam::DVec3,
    partial_tick: f32,
) -> Vec<crate::renderer::pipelines::item_entity::ItemRenderInfo> {
    /// `BlockEntityRenderer.getViewDistance`.
    const VIEW_DISTANCE: f64 = 64.0;
    let mut infos = Vec::new();
    for (pos, be) in game.chunk_store.block_entities.near(eye, VIEW_DISTANCE) {
        let Some(vault) = &be.vault else { continue };
        let Some(stack) = &vault.item else { continue };
        if pos.center().distance_squared(eye) >= VIEW_DISTANCE * VIEW_DISTANCE {
            continue;
        }
        let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
        if game.block_registry.block_state_data(state).id() != "vault" {
            continue;
        }
        let origin = (pos.corner() - anchor).as_vec3();
        let base = glam::Mat4::from_translation(origin + glam::Vec3::new(0.5, 0.4, 0.5))
            * glam::Mat4::from_rotation_y(vault.spin(partial_tick).to_radians());
        push_stack_cluster(
            &mut infos,
            renderer,
            stack,
            base,
            block_lighter::light_coords(world_light, [pos.x, pos.y, pos.z]),
            None,
        );
    }
    infos
}

/// `ItemEntityRenderer.submitMultipleFromCount` of `stack` under `base`.
pub(super) fn push_stack_cluster(
    infos: &mut Vec<crate::renderer::pipelines::item_entity::ItemRenderInfo>,
    renderer: &mut Renderer,
    stack: &pomme_item::ItemStackData,
    base: glam::Mat4,
    light: LightLevels,
    outline_color: Option<u32>,
) {
    use pomme_registry::Registry;
    let name = crate::player::inventory::item_resource_name(stack.kind);
    let Some(model) = dropped_item_model(renderer, &name, Some(stack)) else {
        return;
    };
    let (ground_transform, _, z_size) = dropped_item_geometry(renderer, &model);
    let damage = stack
        .component::<pomme_item::components::Damage>()
        .map_or(0, |component| component.amount);
    emit_item_cluster(
        infos,
        renderer.render_assets(),
        ClusterItem {
            name: &model,
            id: stack.kind.to_u32(),
            damage,
            count: stack.count,
            stack: Some(stack),
        },
        base,
        ground_transform,
        z_size,
        light,
        outline_color,
    );
}

/// A dropped stack's mesh key, its mesh built; none when it draws nothing.
fn dropped_item_model(
    renderer: &mut Renderer,
    name: &str,
    stack: Option<&pomme_item::ItemStackData>,
) -> Option<String> {
    let model = renderer
        .render_assets()
        .model_key(name, stack, &DROPPED_ITEM)?;
    renderer.ensure_item_mesh(&model);
    Some(model)
}

#[allow(clippy::too_many_arguments)]
fn build_item_render_infos(
    entity_store: &crate::entity::ItemEntityStore,
    world_light: &WorldLight,
    renderer: &mut Renderer,
    camera_pos: glam::DVec3,
    anchor: glam::DVec3,
    partial_tick: f32,
    outline: impl Fn(&crate::entity::ItemEntity) -> Option<u32>,
) -> Vec<crate::renderer::pipelines::item_entity::ItemRenderInfo> {
    // TODO: an item's fire flag, and its fire immunity.
    let light = |pos: Position| {
        let eye_height = crate::entity::dimensions::EntityDimensions::eye_height(EntityKind::Item);
        let eye = pos + glam::dvec3(0.0, f64::from(eye_height), 0.0);
        entity_light(world_light, EntityKind::Item, eye, false, 0)
    };
    let mut infos = Vec::new();
    for item in entity_store.visible_items(camera_pos, 64.0) {
        let age_f = item.age as f32 + partial_tick;
        let lerped = item.prev_position.lerp(item.position, partial_tick as f64);
        let Some(model) = dropped_item_model(renderer, &item.item_name, item.stack.as_ref()) else {
            continue;
        };
        let (ground_transform, min_y, z_size) = dropped_item_geometry(renderer, &model);
        emit_item_copies(
            &mut infos,
            renderer.render_assets(),
            &model,
            item.item_id,
            item.damage,
            item.count,
            item.stack.as_ref(),
            (*lerped - anchor).as_vec3(),
            age_f,
            item.bob_offset,
            ground_transform,
            min_y,
            z_size,
            light(lerped),
            outline(item),
        );
    }

    // Pickup fly-animation: the cluster at the lerped position, age frozen at
    // pickup.
    for pickup in entity_store.active_pickups(partial_tick) {
        let age_f = pickup.age as f32 + partial_tick;
        let Some(model) = dropped_item_model(renderer, &pickup.item_name, pickup.stack.as_ref())
        else {
            continue;
        };
        let (ground_transform, min_y, z_size) = dropped_item_geometry(renderer, &model);
        emit_item_copies(
            &mut infos,
            renderer.render_assets(),
            &model,
            pickup.item_id,
            pickup.damage,
            pickup.count,
            pickup.stack.as_ref(),
            (*pickup.position - anchor).as_vec3(),
            age_f,
            pickup.bob_offset,
            ground_transform,
            min_y,
            z_size,
            // TODO: vanilla's `ItemPickupParticle` keeps the item's light from
            // the pickup.
            light(pickup.position),
            // Vanilla's `ItemPickupParticle` clears its outline.
            None,
        );
    }

    infos
}

#[derive(Default)]
struct EntityExtras {
    variant_index: u32,
    overlay_tints: [Option<[f32; 4]>; MAX_OVERLAYS],
    overlay_variants: [u32; MAX_OVERLAYS],
    head_y_offset: f32,
    head_x_rot_deg_override: Option<f32>,
    flap: f32,
    flap_speed: f32,
    body_transform: Option<glam::Mat4>,
    white_overlay_progress: f32,
    render_offset: glam::DVec3,
    armor_stand: crate::renderer::entity_model::ArmorStandPose,
    nose_wobble_speed: f32,
    is_angry: bool,
    tail_angle: f32,
    head_roll_angle: f32,
    shake_anim: f32,
    lie_down_amount: f32,
    lie_down_amount_tail: f32,
    relax_state_one_amount: f32,
    hop_elapsed_secs: Option<f32>,
    /// Base-model tint (wolf wet shade, glow squid dimming, tropical fish
    /// base dye); `None` = white.
    base_tint: Option<[f32; 4]>,
    eat_anim: f32,
    stand_anim: f32,
    feeding_anim: f32,
    animate_tail: bool,
    tentacle_angle: f32,
    squish: f32,
    bat_elapsed_secs: Option<f32>,
    sniffer: crate::renderer::entity_model::SnifferAnims,
    allay: crate::renderer::entity_model::AllayAnims,
    copper_golem: crate::renderer::entity_model::CopperGolemAnims,
    llama_decor: Option<crate::renderer::pipelines::entity_renderer::LlamaDecor>,
    happy_ghast_harness: Option<crate::renderer::pipelines::entity_renderer::ArmorRenderInfo>,
    saddle: Option<crate::renderer::pipelines::entity_renderer::ArmorRenderInfo>,
    happy_ghast: crate::renderer::entity_model::HappyGhastAnims,
    bee: crate::renderer::entity_model::BeeAnims,
    fox: crate::renderer::entity_model::FoxAnims,
    axolotl: crate::renderer::entity_model::AxolotlAnims,
    panda: crate::renderer::entity_model::PandaAnims,
    armadillo: crate::renderer::entity_model::ArmadilloAnims,
    goat: crate::renderer::entity_model::GoatAnims,
    ender_dragon: crate::renderer::entity_model::EnderDragonAnims,
    /// A renderer's own yaw, in place of the interpolated body yaw.
    body_y_rot_deg: Option<f32>,
    wither: crate::renderer::entity_model::WitherAnims,
    parrot: crate::renderer::entity_model::ParrotAnims,
    dolphin_moving: bool,
    turtle: crate::renderer::entity_model::TurtleAnims,
    piglin: crate::renderer::entity_model::PiglinAnims,
    illager: crate::renderer::entity_model::IllagerAnims,
    ravager: crate::renderer::entity_model::RavagerAnims,
    creaking: crate::renderer::entity_model::CreakingAnims,
    warden: crate::renderer::entity_model::WardenAnims,
    breeze: crate::renderer::entity_model::BreezeAnims,
    shulker: crate::renderer::entity_model::ShulkerAnims,
    golem_attack_ticks: f32,
    golem_offer_flower_ticks: u32,
}

/// Only the first overlay slot visible, untinted.
const SLOT0_TINTS: [Option<[f32; 4]>; MAX_OVERLAYS] = {
    let mut tints = [None; MAX_OVERLAYS];
    tints[0] = Some(WHITE_TINT);
    tints
};

const SLOT01_TINTS: [Option<[f32; 4]>; MAX_OVERLAYS] = {
    let mut tints = SLOT0_TINTS;
    tints[1] = Some(WHITE_TINT);
    tints
};

/// An `AbstractSkullBlock` item, which `LivingEntityRenderer` wears as a head.
fn is_skull(item: &pomme_item::ItemStack) -> bool {
    item.as_present().is_some_and(|d| {
        matches!(
            crate::player::inventory::item_resource_name(d.kind).as_str(),
            "skeleton_skull"
                | "wither_skeleton_skull"
                | "zombie_head"
                | "player_head"
                | "creeper_head"
                | "dragon_head"
                | "piglin_head"
        )
    })
}

/// The first overlay slot, untinted, when `shown`; no overlays otherwise.
fn slot0_tints(shown: bool) -> [Option<[f32; 4]>; MAX_OVERLAYS] {
    if shown {
        SLOT0_TINTS
    } else {
        [None; MAX_OVERLAYS]
    }
}

/// Slot-0 overlay picked by a 1-based id (0 draws nothing), as
/// (`overlay_tints`, `overlay_variants`).
fn slot0_overlay(id: u32) -> ([Option<[f32; 4]>; MAX_OVERLAYS], [u32; MAX_OVERLAYS]) {
    (slot0_tints(id != 0), [id.saturating_sub(1), 0, 0, 0, 0])
}

/// `EntityGetter.hasNearbyAlivePlayer`'s players.
fn spawner_players(game: &GameState) -> Vec<DVec3> {
    let local = (!game.dead && !is_spectator(game.player.game_mode)).then(|| *game.player.position);
    let others = game
        .entity_store
        .living
        .values()
        .filter(|e| {
            e.entity_type == EntityKind::Player && e.health > 0.0 && !game.tab_list.is_spectator(e)
        })
        .map(|e| *e.position);
    local.into_iter().chain(others).collect()
}

fn spawner_renders(
    game: &GameState,
    world_light: &WorldLight,
    partial_tick: f32,
    eye: DVec3,
) -> Vec<EntityRenderInfo> {
    game.chunk_store
        .block_entities
        .near(eye, BLOCK_ENTITY_VIEW_DISTANCE)
        .filter_map(|(&pos, be)| {
            let spawner = be.spawner.as_ref()?;
            // TODO: a spawner showing an entity that isn't a mob (an item,
            // TNT, a minecart) draws an empty cage.
            let kind = spawner
                .display
                .filter(|kind| *kind != EntityKind::Player && is_living_mob(kind))?;
            if pos.center().distance_squared(eye) >= BLOCK_ENTITY_VIEW_DISTANCE.powi(2) {
                return None;
            }
            let state = game.chunk_store.get_block_state(pos.x, pos.y, pos.z);
            if game.block_registry.block_state_data(state).id() != "spawner" {
                return None;
            }
            let entity = spawner.display_entity(|| {
                let mut entity = LivingEntity::new(
                    kind,
                    Position::new(0.0, 0.0, 0.0),
                    LookDirection::new(0.0, 0.0),
                    Uuid::nil(),
                );
                entity.apply_spawn_data(&spawner.display_data, &game.registries);
                entity
            });
            let extras = entity_extras(
                0,
                entity,
                partial_tick,
                game.sky_state.game_time as i64,
                game.recipe_book.item_tags(),
            );
            let pose = spawner::body_transform(
                spawner.spin_degrees(partial_tick),
                living_entity_dimensions(entity),
            );
            Some(EntityRenderInfo {
                position: (pos.corner() + spawner::ENTITY_OFFSET).into(),
                entity_kind: kind,
                is_baby: entity.is_baby,
                armor: entity.armor.clone(),
                main_hand: main_hand_kind(entity),
                held_items: held_items(entity),
                body_y_rot_deg: 0.0,
                body_transform: Some(
                    pose * Mat4::from_rotation_y(
                        -extras.body_y_rot_deg.unwrap_or_default().to_radians(),
                    ) * extras.body_transform.unwrap_or(Mat4::IDENTITY),
                ),
                shulker: extras.shulker,
                variant_index: extras.variant_index,
                overlay_tints: extras.overlay_tints,
                overlay_variants: extras.overlay_variants,
                base_tint: extras.base_tint.unwrap_or(WHITE_TINT),
                light: block_lighter::light_coords(world_light, [pos.x, pos.y, pos.z]),
                ..Default::default()
            })
        })
        .collect()
}

fn main_hand_kind(entity: &LivingEntity) -> Option<ItemKind> {
    entity
        .equipment(EquipmentSlot::Mainhand)
        .map(ItemStack::kind)
}

/// `ArmedEntityRenderState`'s right then left hand items.
fn held_items(entity: &LivingEntity) -> [Option<ItemStackData>; 2] {
    [true, false].map(|right| entity.item_held_by_arm(right).and_then(held_stack))
}

fn tick_spawners(game: &mut GameState, camera_pos: DVec3) {
    let players = spawner_players(game);
    for pos in game.chunk_store.block_entities.tick_spawners(&players) {
        let at = pos.corner() + dvec3(fastrand::f64(), fastrand::f64(), fastrand::f64());
        game.particle_store.add_spawner_particles(at, camera_pos);
    }
}

fn entity_extras(
    entity_id: i32,
    e: &crate::entity::LivingEntity,
    alpha: f32,
    game_time: i64,
    item_tags: &crate::recipe::ItemTags,
) -> EntityExtras {
    match e.entity_type {
        EntityKind::Cow | EntityKind::Mooshroom => EntityExtras {
            variant_index: e.variant,
            ..Default::default()
        },
        EntityKind::ArmorStand => {
            let stand = &e.armor_stand;
            // `ArmorStandRenderer.setupRotations`: a hit wobbles it for five
            // ticks.
            let wiggle = (game_time - stand.last_hit) as f32 + alpha;
            EntityExtras {
                armor_stand: crate::renderer::entity_model::ArmorStandPose {
                    poses: stand.poses,
                    show_arms: stand.show_arms(),
                    show_base_plate: stand.show_base_plate(),
                    y_rot_deg: lerp_angle(
                        e.prev_look_dir.y_rot_deg(),
                        e.look_dir.y_rot_deg(),
                        alpha,
                    ),
                },
                body_transform: (wiggle < 5.0).then(|| {
                    glam::Mat4::from_rotation_y(
                        ((wiggle / 1.5 * std::f32::consts::PI).sin() * 3.0).to_radians(),
                    )
                }),
                ..Default::default()
            }
        }
        EntityKind::Chicken => EntityExtras {
            variant_index: e.variant,
            flap: e.prev_flap.lerp(e.flap, alpha),
            flap_speed: e.prev_flap_speed.lerp(e.flap_speed, alpha),
            ..Default::default()
        },
        EntityKind::Sheep => sheep_extras(entity_id, e, alpha),
        EntityKind::Villager => villager_like_extras(e, &VILLAGER_TYPE_HAT),
        EntityKind::ZombieVillager => villager_like_extras(e, &ZOMBIE_VILLAGER_TYPE_HAT),
        EntityKind::Bogged => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            variant_index: e.is_sheared as u32,
            ..Default::default()
        },
        // Always-visible slot-0 overlay (spider eyes, drowned/stray clothing).
        EntityKind::Spider | EntityKind::CaveSpider | EntityKind::Drowned | EntityKind::Stray => {
            EntityExtras {
                overlay_tints: SLOT0_TINTS,
                ..Default::default()
            }
        }
        EntityKind::Enderman => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            // Vanilla `EndermanRenderer.getRenderOffset`: per-frame gaussian
            // x/z shake while screaming.
            render_offset: if e.is_creepy {
                glam::DVec3::new(
                    crate::particle::next_gaussian() * 0.02,
                    0.0,
                    crate::particle::next_gaussian() * 0.02,
                )
            } else {
                glam::DVec3::ZERO
            },
            ..Default::default()
        },
        EntityKind::Slime => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            body_transform: Some(cube_body_transform(e, alpha, true)),
            ..Default::default()
        },
        EntityKind::SulfurCube => sulfur_cube_extras(e, alpha),
        EntityKind::MagmaCube => EntityExtras {
            squish: cube_squish(e, alpha),
            body_transform: Some(cube_size_and_squish(e, alpha, true)),
            ..Default::default()
        },
        EntityKind::Allay => EntityExtras {
            allay: crate::renderer::entity_model::AllayAnims {
                dancing: e.allay.dancing,
                spinning: e.allay.is_spinning(),
                spinning_progress: e
                    .allay
                    .prev_spinning_ticks
                    .lerp(e.allay.spinning_ticks, alpha)
                    / 15.0,
                holding_progress: e
                    .allay
                    .prev_holding_ticks
                    .lerp(e.allay.holding_ticks, alpha)
                    / 5.0,
            },
            ..Default::default()
        },
        EntityKind::CopperGolem => copper_golem_extras(e, alpha),
        EntityKind::Witch => EntityExtras {
            nose_wobble_speed: 0.01 * (entity_id % 10) as f32,
            ..Default::default()
        },
        EntityKind::Wolf => wolf_extras(e, alpha, game_time),
        EntityKind::Cat => cat_extras(e, alpha),
        EntityKind::Horse => {
            // Markings overlay; id 0 = NONE.
            let (overlay_tints, overlay_variants) = slot0_overlay((e.variant >> 8) & 0xFF);
            EntityExtras {
                variant_index: e.variant & 0xFF,
                overlay_tints,
                overlay_variants,
                ..equine_extras(e, alpha)
            }
        }
        EntityKind::Donkey | EntityKind::Mule => EntityExtras {
            variant_index: e.has_chest as u32,
            ..equine_extras(e, alpha)
        },
        EntityKind::SkeletonHorse | EntityKind::ZombieHorse => equine_extras(e, alpha),
        EntityKind::Llama | EntityKind::TraderLlama => llama_extras(e),
        EntityKind::Squid | EntityKind::GlowSquid => squid_extras(e, alpha),
        EntityKind::Bat => EntityExtras {
            bat_elapsed_secs: e.bat_anim_start.map(|s| anim_clock_secs(e, s, alpha)),
            ..Default::default()
        },
        EntityKind::Cod
        | EntityKind::Salmon
        | EntityKind::TropicalFish
        | EntityKind::Pufferfish => fish_extras(e, alpha),
        EntityKind::IronGolem => golem_extras(e, alpha),
        EntityKind::Armadillo => EntityExtras {
            armadillo: armadillo_anims(e, alpha),
            ..Default::default()
        },
        // `GoatRenderer.extractRenderState`.
        EntityKind::Goat => EntityExtras {
            goat: crate::renderer::entity_model::GoatAnims {
                has_left_horn: e.goat.has_left_horn,
                has_right_horn: e.goat.has_right_horn,
                ramming_x_head_rot: e.goat.ramming_x_head_rot(e.is_baby),
            },
            ..Default::default()
        },
        // `DolphinRenderer.extractRenderState`.
        EntityKind::Dolphin => EntityExtras {
            dolphin_moving: e.velocity.x * e.velocity.x + e.velocity.z * e.velocity.z > 1.0e-7,
            ..Default::default()
        },
        // `TurtleRenderer.extractRenderState`.
        EntityKind::Turtle => EntityExtras {
            turtle: crate::renderer::entity_model::TurtleAnims {
                on_land: !e.is_in_water && e.on_ground,
                laying_egg: e.laying_egg,
                has_egg: !e.is_baby && e.has_egg,
            },
            ..Default::default()
        },
        EntityKind::Bee => bee_extras(e, alpha, game_time),
        EntityKind::Fox => fox_extras(e, alpha),
        EntityKind::Axolotl => EntityExtras {
            variant_index: e.variant,
            axolotl: axolotl_anims(e, alpha),
            ..Default::default()
        },
        // `PolarBear.getStandingAnimationScale`.
        EntityKind::PolarBear => EntityExtras {
            stand_anim: lerp(alpha, e.prev_stand_anim, e.stand_anim) / 6.0,
            ..Default::default()
        },
        EntityKind::Panda => panda_extras(e, alpha),
        // `AbstractHoglinRenderer.extractRenderState`.
        EntityKind::Hoglin | EntityKind::Zoglin => EntityExtras {
            golem_attack_ticks: e.golem_attack_ticks.into(),
            ..Default::default()
        },
        // `RavagerRenderer.extractRenderState`.
        EntityKind::Ravager => EntityExtras {
            ravager: crate::renderer::entity_model::RavagerAnims {
                stunned_ticks: remaining_ticks(e.ravager.stunned_ticks(), alpha),
                attack_ticks: remaining_ticks(e.golem_attack_ticks, alpha),
                roar_animation: e.ravager.roar_animation(alpha),
            },
            ..Default::default()
        },
        EntityKind::EnderDragon => ender_dragon_extras(e, alpha),
        // `PhantomRenderer.extractRenderState`, `setupRotations` and `scale`,
        // and its `PhantomEyesLayer`.
        EntityKind::Warden => warden_extras(e, alpha),
        // `BreezeRenderer.extractRenderState` and its wind and eyes layers.
        EntityKind::Breeze => {
            let b = &e.breeze;
            let clock = |start: Option<u32>| start.map(|start| anim_clock_secs(e, start, alpha));
            EntityExtras {
                breeze: crate::renderer::entity_model::BreezeAnims {
                    idle: clock(b.idle_start()),
                    shoot: clock(b.shoot_start()),
                    slide: clock(b.slide_start()),
                    slide_back: clock(b.slide_back_start()),
                    inhale: clock(b.inhale_start()),
                    long_jump: clock(b.long_jump_start()),
                },
                overlay_tints: SLOT01_TINTS,
                ..Default::default()
            }
        }
        // `ShulkerRenderer.extractRenderState` and `setupRotations`, which
        // turns by the body yaw plus 180. The head turns by the raw yaws.
        EntityKind::Shulker => EntityExtras {
            variant_index: e.variant,
            render_offset: e
                .shulker
                .render_offset(BlockPos::containing(*e.position), alpha),
            body_y_rot_deg: Some(
                lerp_angle(e.prev_body_y_rot_deg, e.body_y_rot_deg, alpha) + 180.0,
            ),
            body_transform: Some(crate::renderer::entity_model::shulker_body_transform(
                e.shulker.attach_face,
            )),
            shulker: crate::renderer::entity_model::ShulkerAnims {
                peek: e.shulker.peek_amount(alpha),
                head_y_rot_deg: e.head_y_rot_deg - 180.0 - e.body_y_rot_deg,
            },
            ..Default::default()
        },
        // `CreakingRenderer.extractRenderState` and its eyes layer.
        EntityKind::Creaking => {
            let c = &e.creaking;
            let clock = |start: Option<u32>| start.map(|start| anim_clock_secs(e, start, alpha));
            EntityExtras {
                creaking: crate::renderer::entity_model::CreakingAnims {
                    attack: clock(c.attack_start()),
                    invulnerability: clock(c.invulnerability_start()),
                    death: clock(c.death_start()),
                    can_move: c.can_move(),
                    eyes_glowing: c.eyes_glowing(),
                },
                overlay_tints: slot0_tints(c.eyes_glowing()),
                ..Default::default()
            }
        }
        EntityKind::Phantom => EntityExtras {
            overlay_tints: SLOT0_TINTS,
            flap: crate::app::phantom::flap_time(entity_id, e.age_in_ticks as f32 + alpha),
            body_transform: Some(crate::renderer::entity_model::phantom_body_transform(
                e.view_look(alpha).x_rot_deg(),
                e.phantom_size,
            )),
            ..Default::default()
        },
        EntityKind::Wither => wither_extras(e, alpha),
        // `GhastRenderer` and `VexRenderer.getTextureLocation`.
        EntityKind::Ghast | EntityKind::Vex => EntityExtras {
            variant_index: e.is_charging as u32,
            ..Default::default()
        },
        EntityKind::HappyGhast => happy_ghast_extras(e, item_tags),
        EntityKind::Piglin | EntityKind::PiglinBrute | EntityKind::ZombifiedPiglin => {
            EntityExtras {
                piglin: piglin_anims(e, alpha, item_tags),
                ..Default::default()
            }
        }
        kind if crate::entity::is_illager(kind) => EntityExtras {
            illager: illager_anims(e, alpha),
            ..Default::default()
        },
        // `StriderRenderer.extractRenderState` and `getTextureLocation`.
        EntityKind::Strider => EntityExtras {
            variant_index: e.is_suffocating as u32,
            saddle: e
                .equipment(EquipmentSlot::Saddle)
                .and_then(crate::renderer::pipelines::entity_renderer::equipment_render_info),
            ..Default::default()
        },
        EntityKind::Parrot => parrot_extras(e, alpha),
        EntityKind::Sniffer => EntityExtras {
            sniffer: sniffer_anims(e, alpha),
            ..Default::default()
        },
        EntityKind::Rabbit => EntityExtras {
            // "Toast" overrides the variant texture (slot 7).
            variant_index: if e.custom_name.as_deref() == Some("Toast") {
                7
            } else {
                e.variant
            },
            hop_elapsed_secs: e.hop_anim_start.map(|s| anim_clock_secs(e, s, alpha)),
            ..Default::default()
        },
        EntityKind::Creeper => creeper_extras(e, alpha),
        _ if crate::entity::is_boat(e.entity_type) => {
            let boat = &e.boat_sim;
            EntityExtras {
                // `BoatRenderer.submitTypeAdditions`: the water patch, unless
                // the boat is under water.
                overlay_tints: slot0_tints(!boat.is_under_water()),
                body_transform: Some(crate::renderer::entity_model::boat_body_transform(
                    boat.hurt.wobble_degrees(alpha),
                    boat.bubble_angle(alpha),
                    boat.is_under_water(),
                )),
                ..Default::default()
            }
        }
        _ => EntityExtras::default(),
    }
}

/// Vanilla `WitherBossRenderer.extractRenderState`, `getTextureLocation`
/// and `scale` (2, shrinking while invulnerable), and `WitherArmorLayer`
/// while powered.
fn wither_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let w = &e.wither;
    let invulnerable = if w.invulnerable_ticks > 0 {
        w.invulnerable_ticks as f32 - alpha
    } else {
        0.0
    };
    let ticks = invulnerable.floor() as i32;
    let plain_texture = ticks <= 0 || ticks <= 80 && ticks / 5 % 2 == 1;
    let scale = 2.0 - invulnerable / 220.0 * 0.5;
    EntityExtras {
        variant_index: u32::from(!plain_texture),
        wither: crate::renderer::entity_model::WitherAnims {
            x_head_rots: w.x_rot_heads,
            y_head_rots: w.y_rot_heads,
        },
        overlay_tints: slot0_tints(crate::entity::wither::is_powered(e.health, e.max_health)),
        body_transform: Some(glam::Mat4::from_scale(glam::Vec3::splat(scale))),
        ..Default::default()
    }
}

/// Vanilla `PiglinRenderer.extractRenderState` with `Piglin.getArmPose` and
/// `PiglinBrute.getArmPose`; a zombified piglin keeps the `DEFAULT` pose.
fn piglin_anims(
    e: &crate::entity::LivingEntity,
    alpha: f32,
    item_tags: &crate::recipe::ItemTags,
) -> crate::renderer::entity_model::PiglinAnims {
    use pomme_registry::builtin::{DataComponentKind, ItemKind};

    use crate::renderer::entity_model::PiglinArmPose;
    let held = |slot| e.equipment(slot).and_then(|stack| stack.as_present());
    let (main, off) = (held(EquipmentSlot::Mainhand), held(EquipmentSlot::Offhand));
    // `AbstractPiglin.isHoldingMeleeWeapon`.
    let melee = e.aggressive && main.is_some_and(|d| d.has_component(DataComponentKind::Tool));
    let arm_pose = match e.entity_type {
        EntityKind::PiglinBrute if melee => PiglinArmPose::AttackingWithMeleeWeapon,
        EntityKind::Piglin if e.is_dancing => PiglinArmPose::Dancing,
        EntityKind::Piglin if off.is_some_and(|d| item_tags.is_tagged("piglin_loved", d.kind)) => {
            PiglinArmPose::AdmiringItem
        }
        EntityKind::Piglin if melee => PiglinArmPose::AttackingWithMeleeWeapon,
        EntityKind::Piglin if e.is_charging_crossbow => PiglinArmPose::CrossbowCharge,
        // `isHolding(Items.CROSSBOW) &&
        // CrossbowItem.isCharged(getWeaponItem())`.
        EntityKind::Piglin
            if e.is_holding(ItemKind::Crossbow)
                && main
                    .and_then(|d| d.component::<pomme_item::components::ChargedProjectiles>())
                    .is_some_and(|charged| !charged.items.is_empty()) =>
        {
            PiglinArmPose::CrossbowHold
        }
        _ => PiglinArmPose::Default,
    };
    armed_anims(e, alpha, arm_pose)
}

/// Vanilla `IllagerRenderer.extractRenderState` with each illager's
/// `getArmPose`.
// TODO: a casting spellcaster's `ENTITY_EFFECT` hand particles
// (`SpellcasterIllager.tick`; no entity effect particle yet).
fn illager_anims(
    e: &crate::entity::LivingEntity,
    alpha: f32,
) -> crate::renderer::entity_model::IllagerAnims {
    use pomme_registry::builtin::ItemKind;

    use crate::renderer::entity_model::IllagerArmPose as Pose;
    // `SpellcasterIllager.isCastingSpell`.
    let casting = e.spell_id > 0;
    let arm_pose = match e.entity_type {
        EntityKind::Pillager if e.is_charging_crossbow => Pose::CrossbowCharge,
        EntityKind::Pillager if e.is_holding(ItemKind::Crossbow) => Pose::CrossbowHold,
        EntityKind::Pillager if e.aggressive => Pose::Attacking,
        EntityKind::Pillager => Pose::Neutral,
        EntityKind::Vindicator if e.aggressive => Pose::Attacking,
        EntityKind::Evoker | EntityKind::Illusioner if casting => Pose::Spellcasting,
        EntityKind::Vindicator | EntityKind::Evoker if e.is_celebrating => Pose::Celebrating,
        EntityKind::Illusioner if e.aggressive => Pose::BowAndArrow,
        _ => Pose::Crossed,
    };
    armed_anims(e, alpha, arm_pose)
}

/// Vanilla `WardenRenderer.extractRenderState`, and its emissive layers'
/// alphas as the overlay tints; a layer at most `1.0E-5` is skipped, and all
/// of them while it's invisible.
fn warden_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let w = &e.warden;
    let clock = |start: Option<u32>| start.map(|start| anim_clock_secs(e, start, alpha));
    let warden = crate::renderer::entity_model::WardenAnims {
        tendril: w.tendril_animation(alpha),
        heart: w.heart_animation(alpha),
        roar: clock(w.roar_start()),
        sniff: clock(w.sniff_start()),
        emerge: clock(w.emerge_start()),
        digging: clock(w.digging_start()),
        attack: clock(w.attack_start()),
        sonic_boom: clock(w.sonic_boom_start()),
    };
    let alphas =
        crate::renderer::entity_model::warden_layer_alphas(e.age_in_ticks as f32 + alpha, &warden);
    let mut overlay_tints = [None; MAX_OVERLAYS];
    for (tint, layer_alpha) in overlay_tints.iter_mut().zip(alphas) {
        *tint = (!e.is_invisible && layer_alpha > 1.0e-5).then_some([1.0, 1.0, 1.0, layer_alpha]);
    }
    EntityExtras {
        warden,
        overlay_tints,
        ..Default::default()
    }
}

/// Vanilla `GuardianRenderer.extractRenderState`: what its eye watches (its
/// attack target, else the camera entity) and the beam to its target.
fn guardian_anims(
    e: &crate::entity::LivingEntity,
    partial: f32,
    game: &GameState,
    camera_eye: Option<glam::DVec3>,
) -> crate::renderer::entity_model::GuardianAnims {
    use crate::renderer::entity_model::{GuardianAnims, GuardianBeam};
    if !crate::entity::is_guardian(e.entity_type) {
        return GuardianAnims::default();
    }
    // The attack target's middle and eye, as `GuardianRenderer.getPosition`
    // and `getEyePosition` find them.
    let target = (e.guardian.attack_target != 0)
        .then(|| {
            let id = e.guardian.attack_target;
            if id == game.player.entity_id {
                let pos = game
                    .player
                    .prev_position
                    .lerp(game.player.position, f64::from(partial));
                Some((
                    *pos + glam::DVec3::Y * game.player.height() * 0.5,
                    *pos + glam::DVec3::Y * f64::from(game.player.target_eye_height()),
                ))
            } else {
                let target = game.entity_store.living.get(&id)?;
                let pos = target
                    .prev_position
                    .lerp(target.position, f64::from(partial));
                let height = crate::entity::living_entity_dimensions(target).height;
                Some((
                    *pos + glam::DVec3::Y * f64::from(height) * 0.5,
                    *target.eye_position(partial),
                ))
            }
        })
        .flatten();
    let eye = *e.eye_position(partial);
    let look_at = if e.guardian.attack_target != 0 {
        target.map(|(_, target_eye)| target_eye)
    } else {
        camera_eye
    };
    GuardianAnims {
        spikes: e.guardian.spikes(partial),
        tail: e.guardian.tail(partial),
        look: look_at.map(|look_at| (eye, look_at, e.view_look(partial).as_vec().as_dvec3())),
        beam: target.map(|(middle, _)| GuardianBeam {
            vector: (middle - eye).as_vec3(),
            eye_height: (eye.y - e.prev_position.lerp(e.position, f64::from(partial)).y) as f32,
            time: e.guardian.attack_time(partial),
            scale: e.guardian.attack_scale(e.entity_type, partial),
        }),
    }
}

/// `ArmedEntityRenderState`'s main arm and use clock, with the renderer's
/// `arm_pose`.
fn armed_anims<P>(
    e: &crate::entity::LivingEntity,
    alpha: f32,
    arm_pose: P,
) -> crate::renderer::entity_model::ArmedAnims<P> {
    crate::renderer::entity_model::ArmedAnims {
        arm_pose,
        left_handed: e.left_handed,
        ticks_using_item: e.use_item_ticks.map_or(0.0, |ticks| ticks as f32 + alpha),
    }
}

/// Vanilla `HappyGhastRenderer.extractRenderState`, its
/// `SimpleEquipmentLayer` (any equippable body item with an asset) and
/// `RopesLayer.submit` (a leash holder in a harness).
fn happy_ghast_extras(
    e: &crate::entity::LivingEntity,
    item_tags: &crate::recipe::ItemTags,
) -> EntityExtras {
    let body = e.equipment(EquipmentSlot::Body);
    let ropes = e.is_leash_holder
        && body
            .and_then(|stack| stack.as_present())
            .is_some_and(|d| item_tags.is_tagged("harnesses", d.kind));
    EntityExtras {
        happy_ghast_harness: body
            .and_then(crate::renderer::pipelines::entity_renderer::equipment_render_info),
        happy_ghast: crate::renderer::entity_model::HappyGhastAnims {
            has_body_item: body.is_some(),
            is_ridden: e.is_vehicle,
        },
        overlay_tints: slot0_tints(ropes),
        ..Default::default()
    }
}

/// Vanilla `EnderDragonRenderer.extractRenderState` and `submit`'s pose:
/// turned by the yaw 7 ticks back and pitched by the climb, then pushed a
/// block forward.
fn ender_dragon_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    use crate::renderer::entity_model::{DRAGON_HISTORY, EnderDragonAnims};
    let d = &e.ender_dragon;
    let partial = if e.health <= 0.0 { 0.0 } else { alpha };
    let history = std::array::from_fn::<_, DRAGON_HISTORY, _>(|delay| {
        d.history.get_lerped(delay as i32, partial)
    });
    let climb = (history[5].y - history[10].y) as f32;
    EntityExtras {
        ender_dragon: EnderDragonAnims {
            flap_time: lerp(alpha, d.prev_flap_time, d.flap_time),
            history,
            is_landing_or_taking_off: d.is_landing_or_taking_off(),
            is_sitting: d.is_sitting(),
            distance_to_egg: d.distance_to_egg,
        },
        // `entity_matrix` turns by 180 minus this: vanilla's `-yr`.
        body_y_rot_deg: Some(180.0 + history[7].y_rot),
        // The eyes.
        overlay_tints: SLOT0_TINTS,
        body_transform: Some(
            glam::Mat4::from_rotation_x((climb * 10.0).to_radians())
                * glam::Mat4::from_translation(glam::Vec3::Z),
        ),
        ..Default::default()
    }
}

/// Vanilla `LlamaRenderer.extractRenderState` and `LlamaDecorLayer.submit`:
/// babies show neither a chest nor a carpet, and a body item with an
/// equipment asset replaces the trader decor.
fn llama_extras(e: &crate::entity::LivingEntity) -> EntityExtras {
    use crate::renderer::pipelines::entity_renderer::{
        ArmorRenderInfo, LlamaDecor, equipment_render_info,
    };
    let has_chest = !e.is_baby && e.has_chest;
    let body = e
        .equipment(EquipmentSlot::Body)
        .and_then(equipment_render_info);
    let equipment = match body {
        Some(body) if !e.is_baby => Some(body),
        // `EquipmentAssets.TRADER_LLAMA(_BABY)` with an empty stack.
        _ if e.entity_type == EntityKind::TraderLlama => Some(ArmorRenderInfo {
            asset_id: if e.is_baby {
                "minecraft:trader_llama_baby".into()
            } else {
                "minecraft:trader_llama".into()
            },
            dyed_color: None,
        }),
        _ => None,
    };
    EntityExtras {
        variant_index: e.variant + if has_chest { 4 } else { 0 },
        llama_decor: equipment.map(|equipment| LlamaDecor {
            equipment,
            has_chest,
        }),
        ..Default::default()
    }
}

/// Vanilla `FoxRenderer.extractRenderState` and `setupRotations` (the
/// pounce / faceplant pitch). `variant_index = variant * 2 + sleeping`.
// TODO: `FoxHeldItemLayer` (the item in the fox's mouth).
fn fox_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let f = &e.fox;
    let fox = crate::renderer::entity_model::FoxAnims {
        head_roll_angle: e.interested_angle(alpha) * 0.11 * std::f32::consts::PI,
        crouch_amount: lerp(alpha, f.crouch_amount_o, f.crouch_amount),
        is_crouching: f.is_crouching(),
        is_sleeping: f.is_sleeping(),
        is_sitting: e.is_sitting,
        is_faceplanted: f.is_faceplanted(),
        is_pouncing: f.is_pouncing(),
        leg_motion_pos: if f.is_faceplanted() {
            crate::renderer::entity_model::advance_fox_leg_motion_pos(e.is_baby)
        } else {
            0.0
        },
    };
    let x_rot = e.view_look(alpha).x_rot_deg();
    EntityExtras {
        variant_index: e.variant * 2 + u32::from(fox.is_sleeping),
        body_transform: (fox.is_pouncing || fox.is_faceplanted)
            .then(|| glam::Mat4::from_rotation_x((-x_rot).to_radians())),
        fox,
        ..Default::default()
    }
}

/// Vanilla `PandaRenderer.extractRenderState` and `setupRotations`;
/// `variant_index` is the shown gene.
// TODO: `PandaHoldsItemLayer` (the held bamboo/cake while sitting).
fn panda_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let p = &e.panda;
    let panda = crate::renderer::entity_model::PandaAnims {
        is_unhappy: e.unhappy_counter > 0,
        is_sneezing: p.is_sneezing(),
        sneeze_time: p.sneeze_counter,
        is_eating: p.is_eating(),
        is_scared: p.is_scared,
        sit_amount: lerp(alpha, p.sit_amount_o, p.sit_amount),
        lie_on_back_amount: lerp(alpha, p.on_back_amount_o, p.on_back_amount),
        roll_amount: if e.is_baby {
            0.0
        } else {
            lerp(alpha, p.roll_amount_o, p.roll_amount)
        },
        roll_time: if p.roll_counter > 0 {
            p.roll_counter as f32 + alpha
        } else {
            0.0
        },
    };
    let x_rot = e.view_look(alpha).x_rot_deg();
    EntityExtras {
        variant_index: p.variant(),
        body_transform: crate::renderer::entity_model::panda_body_transform(
            &panda,
            e.is_baby,
            x_rot,
            e.age_in_ticks as f32 + alpha,
        ),
        panda,
        ..Default::default()
    }
}

/// Vanilla `BeeRenderer.extractRenderState` and `getTextureLocation`
/// (variants: plain, nectar, angry, angry with nectar).
fn bee_extras(e: &crate::entity::LivingEntity, alpha: f32, game_time: i64) -> EntityExtras {
    // `NeutralMob.isAngry`.
    let is_angry = e.anger_end_time > 0 && e.anger_end_time - game_time > 0;
    let has_nectar = e.bee.has_nectar();
    EntityExtras {
        variant_index: u32::from(is_angry) * 2 + u32::from(has_nectar),
        bee: crate::renderer::entity_model::BeeAnims {
            roll_amount: lerp(alpha, e.bee.prev_roll_amount, e.bee.roll_amount),
            has_stinger: !e.bee.has_stung(),
            is_on_ground: e.on_ground && e.velocity.length_squared() < 1.0e-7,
            is_angry,
        },
        ..Default::default()
    }
}

/// Vanilla `ParrotRenderer.extractRenderState` (`ParrotModel.getPose`).
fn parrot_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    use crate::renderer::entity_model::ParrotPose;
    let flap = lerp(alpha, e.prev_flap, e.flap);
    let flap_speed = lerp(alpha, e.prev_flap_speed, e.flap_speed);
    let pose = if e.party_parrot {
        ParrotPose::Party
    } else if e.is_sitting {
        ParrotPose::Sitting
    } else if !e.on_ground {
        ParrotPose::Flying
    } else {
        ParrotPose::Standing
    };
    EntityExtras {
        variant_index: e.variant,
        parrot: crate::renderer::entity_model::ParrotAnims {
            flap_angle: (flap.sin() + 1.0) * flap_speed,
            pose,
        },
        ..Default::default()
    }
}

/// Vanilla `AxolotlRenderer.extractRenderState`.
fn axolotl_anims(
    e: &crate::entity::LivingEntity,
    alpha: f32,
) -> crate::renderer::entity_model::AxolotlAnims {
    use crate::entity::BabyAxolotlAnim as A;
    let sim = &e.axolotl;
    let mut anims = crate::renderer::entity_model::AxolotlAnims {
        playing_dead_factor: sim.playing_dead_animator.factor(alpha),
        in_water_factor: sim.in_water_animator.factor(alpha),
        on_ground_factor: sim.on_ground_animator.factor(alpha),
        moving_factor: sim.moving_animator.factor(alpha),
        ..Default::default()
    };
    if let Some((anim, start)) = sim.baby_anim {
        let clock = Some(anim_clock_secs(e, start, alpha));
        match anim {
            A::Swim => anims.swim = clock,
            A::Walk => anims.walk = clock,
            A::IdleUnderWater => anims.idle_under_water = clock,
            A::IdleUnderWaterOnGround => anims.idle_under_water_on_ground = clock,
            A::IdleOnGround => anims.idle_on_ground = clock,
            A::PlayDead => anims.play_dead = clock,
            // `BabyAxolotlModel` never reads this state.
            A::WalkUnderWater => {}
        }
    }
    anims
}

/// Vanilla `ArmadilloRenderer.extractRenderState`.
fn armadillo_anims(
    e: &crate::entity::LivingEntity,
    alpha: f32,
) -> crate::renderer::entity_model::ArmadilloAnims {
    let a = &e.armadillo;
    // `AnimationState.getTimeInMillis`, whose start may sit before tick 0
    // after a `fastForward`.
    let clock = |start: Option<i64>| {
        start.map(|s| ((e.age_in_ticks as f32 + alpha - s as f32) * 50.0) as i64 as f32 / 1000.0)
    };
    crate::renderer::entity_model::ArmadilloAnims {
        hiding_in_shell: a.hiding_in_shell(),
        roll_out: clock(a.roll_out_start),
        roll_up: clock(a.roll_up_start),
        peek: clock(a.peek_start),
    }
}

/// Vanilla `SnifferRenderer.extractRenderState`.
fn sniffer_anims(
    e: &crate::entity::LivingEntity,
    alpha: f32,
) -> crate::renderer::entity_model::SnifferAnims {
    use crate::entity::SnifferState as S;
    let clock = e.sniffer_anim_start.map(|s| anim_clock_secs(e, s, alpha));
    let mut anims = crate::renderer::entity_model::SnifferAnims {
        searching: e.sniffer_state == S::Searching,
        ..Default::default()
    };
    match e.sniffer_state {
        S::Digging => anims.digging = clock,
        S::Sniffing => anims.sniffing = clock,
        S::Rising => anims.rising = clock,
        S::FeelingHappy => anims.feeling_happy = clock,
        S::Scenting => anims.scenting = clock,
        S::Idling | S::Searching => {}
    }
    anims
}

/// Seconds on a vanilla `AnimationState` clock started at tick `start`
/// (clocks start one tick ahead of the current age, so clamp at 0).
fn anim_clock_secs(e: &crate::entity::LivingEntity, start: u32, alpha: f32) -> f32 {
    (e.age_in_ticks as f32 - start as f32 + alpha).max(0.0) * 0.05
}

/// Copper golem: weathering picks the body and eyes textures.
fn copper_golem_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let g = &e.copper_golem;
    let clock = |start| Some(anim_clock_secs(e, start, alpha));
    let interaction = |state| match g.interaction {
        Some((s, start)) if s == state => clock(start),
        _ => None,
    };
    let (overlay_tints, overlay_variants) = slot0_overlay(g.weather + 1);
    EntityExtras {
        variant_index: g.weather,
        overlay_tints,
        overlay_variants,
        copper_golem: crate::renderer::entity_model::CopperGolemAnims {
            holding_item: [EquipmentSlot::Mainhand, EquipmentSlot::Offhand]
                .into_iter()
                .any(|slot| e.equipment(slot).is_some()),
            idle: g.idle_anim_start.and_then(clock),
            get_item: interaction(1),
            get_no_item: interaction(2),
            drop_item: interaction(3),
            drop_no_item: interaction(4),
        },
        ..Default::default()
    }
}

/// The block a mob's block layer draws (`extractRenderState`): an
/// enderman's carried block, a mooshroom's mushroom
/// (`MushroomCow.Variant.getBlockState`), a snow golem's carved pumpkin.
fn layer_block(
    e: &crate::entity::LivingEntity,
    table: crate::world::block::BlockStateTable,
) -> Option<pomme_block::BlockState> {
    match e.entity_type {
        EntityKind::Enderman => e.carried_block.and_then(|id| table.try_state(id)),
        EntityKind::Mooshroom => {
            let mushroom = if e.variant == 1 {
                "brown_mushroom"
            } else {
                "red_mushroom"
            };
            table.state_with(mushroom, &[])
        }
        EntityKind::SnowGolem if e.has_pumpkin => {
            table.state_with("carved_pumpkin", &[("facing", "north")])
        }
        _ => None,
    }
}

/// Vanilla `CreeperRenderer.scale` and `getWhiteOverlayProgress`: a lit
/// creeper wobbles as it swells and flashes white, and a charged one wears
/// its aura (slot 0).
fn creeper_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let swelling = e.creeper.swelling(alpha);
    let wobble = 1.0 + crate::physics::movement::mth_sin(swelling * 100.0) * swelling * 0.01;
    let g = swelling.clamp(0.0, 1.0);
    let g = g * g * g * g;
    let width = (1.0 + g * 0.4) * wobble;
    let height = (1.0 + g * 0.1) / wobble;
    EntityExtras {
        overlay_tints: slot0_tints(e.powered),
        body_transform: Some(glam::Mat4::from_scale(glam::Vec3::new(
            width, height, width,
        ))),
        white_overlay_progress: if (swelling * 10.0) as i32 % 2 == 0 {
            0.0
        } else {
            swelling.clamp(0.5, 1.0)
        },
        ..Default::default()
    }
}

/// Vanilla `SulfurCubeRenderer.scale`: a carried block stops the squish and
/// hides the inner cube, and a lit fuse swells it like primed TNT. A skull in
/// the body or head slot only hides the inner cube.
fn sulfur_cube_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let body = e.equipment(EquipmentSlot::Body);
    // TODO: a non-block body item resolves to air in vanilla, which still
    // squishes and draws the inner cube.
    let carries_block = body.is_some_and(|item| !is_skull(item));
    let hides_inner = body.is_some() || e.equipment(EquipmentSlot::Head).is_some_and(is_skull);
    let fuse = if e.sulfur_fuse >= 0 {
        e.sulfur_fuse as f32 - alpha + 1.0
    } else {
        0.0
    };
    let swell = if fuse > 0.0 && fuse < 10.0 {
        1.0 + super::non_living::tnt_swell_amount(fuse)
    } else {
        1.0
    };
    let (extra_downscale, v_offset) = if e.is_baby { (1.0, 1.24) } else { (0.5, 0.98) };
    let one_pixel_up = if e.is_invisible { 0.0 } else { 1.0 / 16.0 };
    EntityExtras {
        overlay_tints: if hides_inner {
            [None; MAX_OVERLAYS]
        } else {
            SLOT0_TINTS
        },
        body_transform: Some(
            cube_body_transform(e, alpha, !carries_block)
                * glam::Mat4::from_scale(glam::Vec3::splat(swell * extra_downscale))
                * glam::Mat4::from_translation(glam::Vec3::new(0.0, one_pixel_up - v_offset, 0.0)),
        ),
        ..Default::default()
    }
}

/// `AbstractCubeMobRenderer.downscaleSlightly` (0.999 shrink + a 0.001 drop
/// that tucks the inner body under the shell surface; vanilla's +0.001 is in
/// flipped space = down), then `applySizeAndSquish`.
fn cube_body_transform(e: &crate::entity::LivingEntity, alpha: f32, squishes: bool) -> glam::Mat4 {
    glam::Mat4::from_scale(glam::Vec3::splat(0.999))
        * glam::Mat4::from_translation(glam::Vec3::new(0.0, -0.001, 0.0))
        * cube_size_and_squish(e, alpha, squishes)
}

/// Vanilla `SlimeRenderState.squish`: `lerp(partialTick, oSquish, squish)`.
fn cube_squish(e: &crate::entity::LivingEntity, alpha: f32) -> f32 {
    e.prev_squish + (e.squish - e.prev_squish) * alpha
}

/// Vanilla `AbstractCubeMobRenderer.applySizeAndSquish`.
fn cube_size_and_squish(e: &crate::entity::LivingEntity, alpha: f32, squishes: bool) -> glam::Mat4 {
    let squish = if squishes { cube_squish(e, alpha) } else { 0.0 };
    let size = e.slime_size as f32;
    let ss = squish / (size * 0.5 + 1.0);
    let w = 1.0 / (ss + 1.0);
    glam::Mat4::from_scale(glam::Vec3::new(w * size, size / w, w * size))
}

/// A countdown's remaining ticks at `alpha`, zero once it has run out.
fn remaining_ticks(ticks: u8, alpha: f32) -> f32 {
    if ticks > 0 {
        f32::from(ticks) - alpha
    } else {
        0.0
    }
}

/// Iron golem: `IronGolemRenderer.setupRotations` body sway, the punch /
/// flower countdowns, and the `IronGolemCrackinessLayer` health overlay.
fn golem_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    // `Crackiness.GOLEM` thresholds over max health 100 (attributes aren't
    // parsed; vanilla never modifies the golem's).
    let crack_level = match e.health / 100.0 {
        f if f < 0.25 => 3,
        f if f < 0.5 => 2,
        f if f < 0.75 => 1,
        _ => 0,
    };
    let (overlay_tints, overlay_variants) = slot0_overlay(crack_level);
    EntityExtras {
        golem_attack_ticks: remaining_ticks(e.golem_attack_ticks, alpha),
        golem_offer_flower_ticks: e.golem_offer_flower_ticks as u32,
        // +-6.5 degree roll in step with the walk cycle.
        body_transform: (e.walk_speed(alpha) >= 0.01).then(|| {
            let sway = 6.5 * triangle_wave(e.walk_pos(alpha) + 6.0, 13.0);
            glam::Mat4::from_rotation_z(sway.to_radians())
        }),
        overlay_tints,
        overlay_variants,
        ..Default::default()
    }
}

/// Squid tentacle stroke + the `SquidRenderer.setupRotations` body pitch and
/// axial spin; glow squid adds the post-hurt dimming.
fn squid_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let x_rot = e.prev_x_body_rot + (e.x_body_rot - e.prev_x_body_rot) * alpha;
    // z_body_rot grows without bound; wrap only here, after the lerp.
    let z_rot = (e.prev_z_body_rot + (e.z_body_rot - e.prev_z_body_rot) * alpha).rem_euclid(360.0);
    let (up, down) = if e.is_baby { (0.25, -0.6) } else { (0.5, -1.2) };
    EntityExtras {
        tentacle_angle: e.prev_tentacle_angle + (e.tentacle_angle - e.prev_tentacle_angle) * alpha,
        // The axial spin is applied about Y, after the pitch (vanilla).
        body_transform: Some(
            glam::Mat4::from_translation(glam::Vec3::new(0.0, up, 0.0))
                * glam::Mat4::from_rotation_x(x_rot.to_radians())
                * glam::Mat4::from_rotation_y(z_rot.to_radians())
                * glam::Mat4::from_translation(glam::Vec3::new(0.0, down, 0.0)),
        ),
        ..Default::default()
    }
}

/// The four fish renderers' `setupRotations`: body wobble about Y, the
/// on-land 90 degree flop roll, and the pufferfish bob; plus per-kind variant
/// and tint selection.
fn fish_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    use std::f32::consts::FRAC_PI_2;
    let age = e.age_in_ticks as f32 + alpha;
    if e.entity_type == EntityKind::Pufferfish {
        return EntityExtras {
            variant_index: e.puff_state as u32,
            render_offset: glam::DVec3::new(0.0, ((age * 0.05).cos() * 0.08) as f64, 0.0),
            ..Default::default()
        };
    }
    // Only the salmon scales its wobble when out of water.
    let (amp, ang) = if e.entity_type == EntityKind::Salmon && !e.is_in_water {
        (1.3, 1.7)
    } else {
        (1.0, 1.0)
    };
    let wobble = (amp * 4.3 * (ang * 0.6 * age).sin()).to_radians();
    let mut m = glam::Mat4::from_rotation_y(wobble);
    if !e.is_in_water {
        let t = if e.entity_type == EntityKind::Cod {
            glam::Vec3::new(0.1, 0.1, -0.1)
        } else {
            glam::Vec3::new(0.2, 0.1, 0.0)
        };
        m *= glam::Mat4::from_translation(t) * glam::Mat4::from_rotation_z(FRAC_PI_2);
    }
    let mut extras = EntityExtras {
        body_transform: Some(m),
        ..Default::default()
    };
    match e.entity_type {
        EntityKind::Salmon => extras.variant_index = e.variant,
        EntityKind::TropicalFish => {
            // Packed variant: b0 shape, b1 pattern, b2 base dye, b3 pattern
            // dye. An unknown shape/pattern pair falls back to KOB (small,
            // pattern 0) like vanilla's sparse id map.
            let v = e.variant as i32;
            let (shape, pattern) = match ((v & 0xFF) as usize, ((v >> 8) & 0xFF) as u32) {
                (shape @ 0..=1, pattern @ 0..=5) => (shape, pattern),
                _ => (0, 0),
            };
            extras.variant_index = shape as u32;
            extras.base_tint = Some(dye_color_tint(((v >> 16) & 0xFF) as u8));
            extras.overlay_tints[shape] = Some(dye_color_tint(((v >> 24) & 0xFF) as u8));
            extras.overlay_variants = [pattern, pattern, 0, 0, 0];
        }
        _ => {}
    }
    extras
}

fn equine_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    EntityExtras {
        eat_anim: e.prev_eat_anim + (e.eat_anim - e.prev_eat_anim) * alpha,
        stand_anim: e.prev_stand_anim + (e.stand_anim - e.prev_stand_anim) * alpha,
        feeding_anim: e.prev_mouth_anim + (e.mouth_anim - e.prev_mouth_anim) * alpha,
        animate_tail: e.tail_swishing(),
        ..Default::default()
    }
}

/// Wolf texture state (`variant_index = variant * 3 + state`, tame > angry >
/// wild priority), collar tint, tail angle, and the beg/shake/wet values.
fn wolf_extras(e: &crate::entity::LivingEntity, alpha: f32, game_time: i64) -> EntityExtras {
    use std::f32::consts::PI;
    let is_angry = e.anger_end_time > 0 && e.anger_end_time > game_time;
    let state = if e.is_tame {
        1
    } else if is_angry {
        2
    } else {
        0
    };
    let tail_angle = if is_angry {
        1.5393804
    } else if e.is_tame {
        // Tame wolves carry their health in the tail; tame max health is a
        // fixed 40 (`applyTamingSideEffects`), attributes aren't parsed.
        let max_health = 40.0;
        (0.55 - (max_health - e.health) / max_health * 0.4) * PI
    } else {
        0.62831855
    };
    let mut overlay_tints = [None; MAX_OVERLAYS];
    if e.is_tame {
        overlay_tints[0] = Some(dye_color_tint(e.collar_color));
    }
    let wet = e.wet_shade(alpha);
    EntityExtras {
        variant_index: e.variant * 3 + state,
        overlay_tints,
        is_angry,
        tail_angle,
        head_roll_angle: e.interested_angle(alpha) * 0.15 * PI,
        shake_anim: e.prev_shake_anim + (e.shake_anim - e.prev_shake_anim) * alpha,
        base_tint: Some([wet, wet, wet, 1.0]),
        ..Default::default()
    }
}

/// Cat collar, pose springs, and the lie-down whole-body roll (vanilla
/// `CatRenderer.setupRotations`).
// TODO: the extra 0.15 offset while lying on a sleeping player.
fn cat_extras(e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let mut overlay_tints = [None; MAX_OVERLAYS];
    if e.is_tame {
        overlay_tints[0] = Some(dye_color_tint(e.collar_color));
    }
    let lie = e.prev_lie_down_amount + (e.lie_down_amount - e.prev_lie_down_amount) * alpha;
    let body_transform = (lie > 0.0).then(|| {
        glam::Mat4::from_translation(glam::Vec3::new(0.4 * lie, 0.15 * lie, 0.1 * lie))
            * glam::Mat4::from_rotation_z((90.0 * lie).to_radians())
    });
    EntityExtras {
        variant_index: e.variant,
        overlay_tints,
        lie_down_amount: lie,
        lie_down_amount_tail: e.prev_lie_down_amount_tail
            + (e.lie_down_amount_tail - e.prev_lie_down_amount_tail) * alpha,
        relax_state_one_amount: e.prev_relax_state_one_amount
            + (e.relax_state_one_amount - e.prev_relax_state_one_amount) * alpha,
        body_transform,
        ..Default::default()
    }
}

fn sheep_extras(entity_id: i32, e: &crate::entity::LivingEntity, alpha: f32) -> EntityExtras {
    let is_jeb = e.custom_name.as_deref() == Some("jeb_");
    let tint = if is_jeb {
        jeb_sheep_tint(entity_id, e.age_in_ticks)
    } else if let Some(c) = e.wool_color {
        wool_color_tint(c)
    } else {
        WHITE_TINT
    };

    let mut overlay_tints = [None; MAX_OVERLAYS];
    if !e.is_sheared {
        if e.is_baby {
            overlay_tints[0] = Some(tint);
        } else {
            let undercoat_visible = is_jeb || e.wool_color.is_some_and(|c| c != 0);
            overlay_tints[0] = if undercoat_visible { Some(tint) } else { None };
            overlay_tints[1] = Some(tint);
        }
    }

    let (pos_scale, angle_scale) = sheep_eat_scales(e.eat_anim_tick, e.prev_eat_anim_tick, alpha);
    let age_scale = if e.is_baby { 0.5 } else { 1.0 };
    let head_y_offset = pos_scale * 9.0 * age_scale;
    let head_x_rot_deg_override = if e.eat_anim_tick > 0 || e.prev_eat_anim_tick > 0 {
        Some(angle_scale)
    } else {
        None
    };

    EntityExtras {
        overlay_tints,
        head_y_offset,
        head_x_rot_deg_override,
        ..Default::default()
    }
}

/// Whether the type texture's built-in hat is fully or partially covered by
/// the profession texture's own hat, per the `villager` sections of the
/// `.png.mcmeta` files under `textures/entity/villager/` (hardcoded — no
/// resource-pack support). 0 = none, 1 = partial, 2 = full.
const VILLAGER_TYPE_HAT: [u8; 7] = [2, 0, 0, 0, 2, 0, 0]; // desert, snow = full
// `zombie_villager/type/` ships no `.mcmeta` files at all.
const ZOMBIE_VILLAGER_TYPE_HAT: [u8; 7] = [0; 7];
const VILLAGER_PROFESSION_HAT: [u8; 15] = [
    0, // none
    0, // armorer
    1, // butcher (partial)
    0, // cartographer
    0, // cleric
    2, // farmer
    2, // fisherman
    2, // fletcher
    0, // leatherworker
    2, // librarian
    0, // mason
    0, // nitwit
    2, // shepherd
    0, // toolsmith
    0, // weaponsmith
];

/// Overlay slots: 0 = biome type (full model), 1 = biome type (no-hat model),
/// 2 = profession, 3 = profession level. Mirrors vanilla
/// `VillagerProfessionLayer.submit`, shared by villager and zombie villager
/// (which differ only in their type-hat `.mcmeta` tables).
fn villager_like_extras(e: &crate::entity::LivingEntity, type_hat_table: &[u8; 7]) -> EntityExtras {
    use crate::entity::villager::VillagerProfession;

    let kind = e.villager_kind as usize;
    let profession = e.villager_profession as usize;

    let type_hat = type_hat_table[kind];
    let prof_hat = VILLAGER_PROFESSION_HAT[profession];
    let type_hat_visible = prof_hat == 0 || (prof_hat == 1 && type_hat != 2);

    let mut overlay_tints = [None; MAX_OVERLAYS];
    overlay_tints[if type_hat_visible { 0 } else { 1 }] = Some(WHITE_TINT);
    // Profession and level layers are adult-only; nitwits have no level badge.
    if !e.is_baby && e.villager_profession != VillagerProfession::None {
        overlay_tints[2] = Some(WHITE_TINT);
        if e.villager_profession != VillagerProfession::Nitwit {
            overlay_tints[3] = Some(WHITE_TINT);
        }
    }

    EntityExtras {
        overlay_tints,
        overlay_variants: [
            kind as u32,
            kind as u32,
            (profession as u32).saturating_sub(1),
            e.villager_level.clamp(1, 5) - 1,
            0,
        ],
        ..Default::default()
    }
}

fn sheep_eat_scales(eat_tick: u8, prev_eat_tick: u8, alpha: f32) -> (f32, f32) {
    use std::f32::consts::PI;

    // Mirrors vanilla Sheep.java:127-149. Linear-blend previous and current
    // tick first so the head dip is smooth between server ticks.
    let interp = prev_eat_tick as f32 + (eat_tick as f32 - prev_eat_tick as f32) * alpha;
    let pos_scale = if interp <= 0.0 {
        0.0
    } else if (4.0..=36.0).contains(&interp) {
        1.0
    } else if interp < 4.0 {
        interp / 4.0
    } else {
        -(interp - 40.0) / 4.0
    };

    let angle_scale = if (4.0..36.0).contains(&interp) {
        let s = (interp - 4.0) / 32.0;
        PI / 5.0 + (PI * 7.0 / 100.0) * (s * 28.7).sin()
    } else if interp > 0.0 {
        PI / 5.0
    } else {
        0.0
    };

    (pos_scale, angle_scale)
}

/// Vanilla `LightmapRenderStateExtractor.tick`: the block light's random
/// walk.
fn tick_block_light_flicker(flicker: f32) -> f32 {
    let r = fastrand::f32;
    (flicker + (r() - r()) * r() * r() * 0.1) * 0.9
}

/// How far the clock is between its last tick and the next.
fn sky_partial_tick(core: &AppCore) -> f32 {
    (core.time_tick_accumulator / TICK_RATE).clamp(0.0, 1.0)
}

/// Vanilla `LightmapRenderStateExtractor.extract`, which samples the
/// attribute probe at the frame's partial tick.
/// TODO: night vision, darkness, boss fog and the end flash.
fn lightmap_info(game: &GameState, brightness: f32, partial_tick: f32) -> LightmapInfo {
    let attributes = game.environment_probe.at(partial_tick);
    let with = |rgb: glam::Vec3, w: f32| rgb.extend(w).to_array();
    LightmapInfo {
        block_light_tint: with(attributes.block_light_tint, game.block_light_flicker + 1.4),
        sky_light_color: with(attributes.sky_light_color, attributes.sky_light_factor),
        ambient_color: with(attributes.ambient_light_color, brightness),
        night_vision_color: with(attributes.night_vision_color, 0.0),
        ..bytemuck::Zeroable::zeroed()
    }
}

#[cfg(test)]
mod tests {
    use super::{
        MeshGate, detached_distance, has_red_overlay, scroll_wheel, section_bit, section_bits,
        tick_block_light_flicker, ticks_to_run, vehicle_chain,
    };
    use crate::app::TICK_RATE;

    /// The chain climbs from a rider to its root vehicle, and a loop stops
    /// after as many steps as there are riders.
    #[test]
    fn vehicle_chains_climb_to_the_root() {
        let stack = std::collections::HashMap::from([(1, 2), (2, 3)]);
        assert_eq!(vehicle_chain(&stack, 1).collect::<Vec<_>>(), [2, 3]);
        assert_eq!(vehicle_chain(&stack, 3).count(), 0);
        let looped = std::collections::HashMap::from([(1, 2), (2, 1)]);
        assert_eq!(vehicle_chain(&looped, 1).count(), 2);
    }

    #[test]
    fn owed_ticks_run_and_keep_the_residual() {
        let mut acc = 2.5 * TICK_RATE;
        assert_eq!(ticks_to_run(&mut acc), 2);
        assert!((acc - 0.5 * TICK_RATE).abs() < 1e-4);
    }

    #[test]
    fn owed_ticks_cap_at_ten_and_drop_the_rest() {
        let mut acc = 25.5 * TICK_RATE;
        assert_eq!(ticks_to_run(&mut acc), 10);
        assert!(acc < TICK_RATE);
    }

    #[test]
    fn mesh_gate_counts_masks_and_takes_them_back() {
        let mut gate = MeshGate::default();
        gate.add(0b1011, 24);
        gate.add(0, 24);
        assert_eq!(
            gate,
            MeshGate {
                visible: 3,
                hidden: 45
            }
        );
        gate.remove(0b1011, 24);
        assert_eq!(
            gate,
            MeshGate {
                visible: 0,
                hidden: 24
            }
        );
    }

    #[test]
    fn block_light_flicker_stays_within_its_steady_bound() {
        // Each step adds under 0.1 before the 0.9 decay, so it never passes
        // 0.9.
        let mut flicker = 0.0;
        for _ in 0..100_000 {
            flicker = tick_block_light_flicker(flicker);
            assert!(flicker.abs() < 0.9, "{flicker}");
        }
    }

    #[test]
    fn third_person_distance_takes_the_further_of_player_and_mount() {
        assert_eq!(detached_distance(4.0, None), 4.0);
        assert_eq!(detached_distance(4.0, Some(8.0)), 8.0);
        assert_eq!(detached_distance(10.0, Some(8.0)), 10.0);
    }

    #[test]
    fn scroll_wheel_matches_scroll_wheel_handler() {
        let mut acc = (0.0, 0.0);
        // Fractions accumulate into whole steps; vertical wins over horizontal.
        assert_eq!(scroll_wheel(&mut acc, (0.0, 0.6)), 0);
        assert_eq!(scroll_wheel(&mut acc, (0.0, 0.6)), 1);
        // A sign flip drops the leftover, and horizontal steps are negated.
        assert_eq!(scroll_wheel(&mut acc, (0.0, -1.0)), -1);
        assert_eq!(scroll_wheel(&mut acc, (1.0, 0.0)), -1);
        // `Math.signum(0)` is 0, so an idle axis clears its leftover.
        let mut acc = (0.5, 0.0);
        assert_eq!(scroll_wheel(&mut acc, (0.0, 0.0)), 0);
        assert_eq!(acc, (0.0, 0.0));
    }

    #[test]
    fn section_bits_cover_the_indices_and_ignore_the_rest() {
        assert_eq!(section_bits(0..3), 0b111);
        assert_eq!(section_bits(0..0), 0);
        assert_eq!(section_bits([2, 5]), 0b100100);
        // A camera outside build height resolves to a section index no column
        // has; it must read as "not compiled", not shift out of range.
        assert_eq!(section_bit(-1), 0);
        assert_eq!(section_bit(32), 0);
        assert_eq!(section_bits(-3..-2), 0);
    }

    #[test]
    fn red_overlay_matches_vanilla_hurt_and_death_timers() {
        assert!(has_red_overlay(1, 0));
        assert!(has_red_overlay(0, 1));
        assert!(!has_red_overlay(0, 0));
    }
}

/// Retain overlay releases until all debug modifiers are up; `None` defers
/// settlement.
fn debug_overlay_release(pending: &mut bool, overlay: bool, modifier_held: bool) -> Option<bool> {
    *pending |= overlay;
    if modifier_held {
        None
    } else {
        Some(std::mem::take(pending))
    }
}

#[cfg(test)]
mod debug_release_tests {
    use winit::keyboard::KeyCode;

    use super::*;
    use crate::app::input::{InputState, KeyBindings};

    #[test]
    fn overlay_release_survives_both_modifier_release_orders() {
        let f3 = InputKey::Keyboard(KeyCode::F3);
        let f6 = InputKey::Keyboard(KeyCode::F6);
        let mut bindings = KeyBindings::default();
        bindings.set(Action::DebugModifier, vec![f3, f6]);
        for order in [[KeyCode::F3, KeyCode::F6], [KeyCode::F6, KeyCode::F3]] {
            let mut input = InputState::released();
            input.set_key_pressed_for_test(KeyCode::F3, true);
            input.set_key_pressed_for_test(KeyCode::F6, true);
            let mut pending = false;
            for (index, code) in order.into_iter().enumerate() {
                input.set_key_pressed_for_test(code, false);
                let result = debug_overlay_release(
                    &mut pending,
                    bindings.matches_key(Action::ToggleOverlay, code),
                    bindings
                        .inputs_for_action(Action::DebugModifier)
                        .any(|key| input.input_pressed(key)),
                );
                assert_eq!(result, if index == 0 { None } else { Some(true) });
            }
            assert!(!pending);
            assert_eq!(
                debug_overlay_release(&mut pending, false, false),
                Some(false)
            );
        }
    }
}

/// `ItemPickupParticle.updatePosition`'s target on collector `id`: halfway
/// up to its eyes. `None` when the client doesn't have it.
pub(crate) fn pickup_target(
    player: &crate::player::LocalPlayer,
    entities: &crate::entity::EntityStore,
    id: i32,
) -> Option<Position> {
    let (feet, eye) = if id == player.entity_id {
        (player.position, player.eye_pos())
    } else {
        let entity = entities.living.get(&id)?;
        (entity.position, entity.eye_position(1.0))
    };
    Some(feet.lerp(eye, 0.5))
}

/// `Entity.getRootVehicle`: the bottom of `id`'s stack, or `id` itself.
pub(crate) fn root_vehicle(vehicle_of: &HashMap<i32, i32>, id: i32) -> i32 {
    vehicle_chain(vehicle_of, id).last().unwrap_or(id)
}

/// The vehicles `id` rides, nearest first, bounded against a malformed loop.
fn vehicle_chain(vehicle_of: &HashMap<i32, i32>, mut id: i32) -> impl Iterator<Item = i32> + '_ {
    std::iter::from_fn(move || {
        id = *vehicle_of.get(&id)?;
        Some(id)
    })
    .take(vehicle_of.len())
}

/// What a projectile can hit this tick (`canBeHitByProjectile`): every
/// alive, pickable entity, with the vehicle it rides at the root.
fn hit_targets(game: &GameState) -> Vec<crate::entity::non_living::HitTarget> {
    use crate::entity::non_living::HitTarget;
    let vehicle_of = game.every_rider_vehicle();
    let root = |id: i32| root_vehicle(&vehicle_of, id);
    let mut targets = Vec::new();
    if !crate::player::is_spectator(game.player.game_mode) && !game.dead {
        targets.push(HitTarget {
            id: game.player.entity_id,
            position: *game.player.position,
            aabb: game.player.bounding_box(),
            root: root(game.player.entity_id),
            is_player: true,
            takes_arrow: false,
            deflects_arrows: false,
            wind_charges_pass: false,
        });
    }
    for (&id, e) in &game.entity_store.living {
        let boat = crate::entity::is_boat(e.entity_type);
        if (boat || e.health > 0.0) && e.is_pickable() && !game.tab_list.is_spectator(e) {
            targets.push(HitTarget {
                id,
                position: *e.position,
                aabb: crate::entity::living_entity_aabb(e),
                root: root(id),
                is_player: e.entity_type == EntityKind::Player,
                // `VehicleEntity.hurtClient` and `RemotePlayer.hurtClient`.
                takes_arrow: boat || e.entity_type == EntityKind::Player,
                deflects_arrows: DEFLECTS_PROJECTILES.contains(&e.entity_type),
                wind_charges_pass: false,
            });
        }
    }
    for (id, e) in game.non_living_store.entities() {
        if e.can_be_hit_by_projectile() {
            targets.push(HitTarget {
                id,
                position: *e.position,
                aabb: e
                    .bounding_box()
                    .unwrap_or_else(|| e.dimensions_box(*e.position)),
                root: root(id),
                is_player: false,
                takes_arrow: e.hurt_client(),
                deflects_arrows: false,
                wind_charges_pass: crate::entity::non_living::is_wind_charge(e.kind)
                    || e.kind == EntityKind::EndCrystal,
            });
        }
    }
    // `Level.getEntities` lists dragon parts after the section entities.
    for (id, position, aabb) in game.entity_store.dragon_parts() {
        targets.push(HitTarget {
            id,
            position,
            aabb,
            root: root(id),
            is_player: false,
            takes_arrow: false,
            deflects_arrows: false,
            wind_charges_pass: false,
        });
    }
    targets
}

/// The non-living entities' client tick, after the item entities'; the ids
/// it discarded.
fn tick_non_living(game: &mut GameState, local_uuid: uuid::Uuid) -> Vec<i32> {
    use crate::entity::non_living::OrbTarget;
    // `ExperienceOrb.followNearbyPlayer` skips spectators.
    let local = (!crate::player::is_spectator(game.player.game_mode)).then(|| OrbTarget {
        id: game.player.entity_id,
        position: *game.player.position,
        eye_height: f64::from(game.player.target_eye_height()),
        dead: game.dead,
    });
    let players: Vec<_> = local
        .into_iter()
        .chain(
            game.entity_store
                .living
                .iter()
                .filter(|(_, e)| {
                    e.entity_type == EntityKind::Player && !game.tab_list.is_spectator(e)
                })
                .map(|(&id, e)| OrbTarget {
                    id,
                    position: *e.position,
                    eye_height: f64::from(e.player_eye_height()),
                    dead: e.health <= 0.0,
                }),
        )
        .collect();
    let player_id = game.player.entity_id;
    let player = crate::entity::non_living::TridentOwner {
        eye: *game.player.eye_pos(),
        is_player: true,
        alive: !game.dead,
        width: f64::from(crate::entity::dimensions::EntityDimensions::of(EntityKind::Player).width),
    };
    let living = &game.entity_store.living;
    let owner_of = |id: i32| {
        if id == player_id {
            return Some(player);
        }
        living
            .get(&id)
            .map(|e| crate::entity::non_living::TridentOwner {
                eye: *e.eye_position(1.0),
                is_player: e.entity_type == EntityKind::Player,
                alive: e.health > 0.0,
                width: f64::from(
                    crate::entity::dimensions::EntityDimensions::of(e.entity_type).width,
                ),
            })
    };
    let local_player = &game.player;
    let entities = &game.entity_store;
    let pickup_target_of = |id: i32| pickup_target(local_player, entities, id);
    let targets = hit_targets(game);
    // Players' scoreboard names, for their teams.
    let player_name = |id: i32| {
        if id == player_id {
            Some(crate::entity::glowing::scoreboard_name(
                &game.tab_list,
                local_uuid,
                Some(local_uuid),
            ))
        } else {
            living.get(&id).map(|e| e.scoreboard_name(&game.tab_list))
        }
    };
    let teams_allow_damage =
        |attacker: i32, target: i32| match (player_name(attacker), player_name(target)) {
            (Some(attacker), Some(target)) => {
                game.scoreboard.teams_allow_damage(&attacker, &target)
            }
            _ => true,
        };
    let world = crate::entity::non_living::TickWorld {
        chunks: &game.chunk_store,
        block_state_table: game.block_registry.block_state_table(),
        tags: game.block_registry.tags(),
        players: &players,
        owner_of: &owner_of,
        pickup_target_of: &pickup_target_of,
        targets: &targets,
        teams_allow_damage: &teams_allow_damage,
        game_time: game.sky_state.game_time,
    };
    let discarded = game.non_living_store.tick(&world);
    for _ in 0..game.non_living_store.rockets_attached_to(player_id) {
        game.player.firework_boost();
    }
    discarded
}
