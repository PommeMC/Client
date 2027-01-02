use std::collections::HashMap;
use std::f32::consts::PI;

use glam::{Mat4, Vec3};
use pomme_item::components::{DirectBannerPattern, ProvidesPotteryPattern};
use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::{BlockEntityKind, ItemKind};
use pomme_registry::data::{BannerPatternKind, BannerPatternKindKey, DecoratedPotPatternKey};
use pomme_registry::{DataRegistry, DataRegistryKey, Holder, Identifier};
use simdnbt::owned::{NbtCompound, NbtTag};

use crate::chat_component::{Component, list_elements};
use crate::lang;
use crate::net::item_codec::SessionNames;
use crate::net::registry_holder::RegistryHolder;
use crate::physics::movement::mth_sin;
use crate::position::{BlockPos, ChunkPos};
use crate::renderer::block_entity_model::SkullKind;
use crate::ui::common::HeadProfile;
use crate::world::beacon::{BeaconLevel, BeaconState};
use crate::world::block::model::Direction;
use crate::world::block::{BlockStateData, BlockStateTable, BlockTags, PropMap};
use crate::world::chunk::ChunkStore;
use crate::world::conduit::ConduitState;
use crate::world::spawner::Spawner;

#[derive(Clone)]
pub struct StoredBlockEntity {
    #[allow(dead_code)]
    pub kind: BlockEntityKind,
    #[allow(dead_code)]
    pub nbt: NbtCompound,
    /// A sign's text, decoded from `nbt` as it arrives.
    pub sign: Option<Box<SignTexts>>,
    /// An end gateway's beam timers.
    pub gateway: Option<GatewayBeam>,
    /// A skull's mouth and ear animation.
    pub skull: Option<SkullAnimation>,
    /// A skull's owner, whose skin a player head draws.
    pub owner: Option<HeadProfile>,
    pub conduit: Option<ConduitState>,
    /// A mob spawner's spin and delay.
    pub spawner: Option<Spawner>,
    /// A decorated pot's last wobble.
    pub pot_wobble: Option<PotWobble>,
    /// A vault's display item and its spin.
    pub vault: Option<VaultDisplay>,
    pub bell: Option<BellShake>,
    pub beacon: Option<Box<BeaconState>>,
}

impl StoredBlockEntity {
    /// An entry made without the connection's registries, like the ones
    /// synthesized from a placed block.
    pub fn new(kind: BlockEntityKind, nbt: NbtCompound) -> Self {
        Self::loaded(kind, nbt, &RegistryHolder::default())
    }

    /// An entry from the data the server sent, whose registry ids `registries`
    /// resolves.
    pub fn loaded(kind: BlockEntityKind, nbt: NbtCompound, registries: &RegistryHolder) -> Self {
        let sign = matches!(kind, BlockEntityKind::Sign | BlockEntityKind::HangingSign)
            .then(|| Box::new(SignTexts::from_nbt(&nbt)));
        let gateway = (kind == BlockEntityKind::EndGateway).then(|| GatewayBeam::from_nbt(&nbt));
        let skull = (kind == BlockEntityKind::Skull).then(SkullAnimation::default);
        let owner = skull.and_then(|_| HeadProfile::of_skull_nbt(&nbt));
        let conduit = (kind == BlockEntityKind::Conduit).then(|| ConduitState::from_nbt(&nbt));
        let spawner = (kind == BlockEntityKind::MobSpawner).then(|| Spawner::from_nbt(&nbt));
        let vault =
            (kind == BlockEntityKind::Vault).then(|| VaultDisplay::from_nbt(&nbt, registries));
        let bell = (kind == BlockEntityKind::Bell).then(BellShake::default);
        Self {
            kind,
            nbt,
            sign,
            gateway,
            skull,
            owner,
            conduit,
            spawner,
            pot_wobble: None,
            vault,
            bell,
            beacon: (kind == BlockEntityKind::Beacon).then(Box::default),
        }
    }

    /// `BlockEntity.triggerEvent`; false for a kind that keeps no event state
    /// here.
    pub fn trigger_event(&mut self, id: u8, data: u8, game_time: i64) -> bool {
        if let Some(gateway) = &mut self.gateway {
            gateway.trigger_event(id);
        } else if let Some(spawner) = &mut self.spawner {
            spawner.trigger_event(id);
        } else if let Some(bell) = &mut self.bell {
            bell.trigger_event(id, data);
        } else if self.kind == BlockEntityKind::DecoratedPot {
            self.pot_wobble = PotWobble::from_event(id, data, game_time).or(self.pot_wobble);
        } else {
            return false;
        }
        true
    }

    /// `BlockEntity.loadWithComponents` on the entity already at its
    /// position: a gateway keeps its cooldown, a skull its animation, a
    /// spawner and a vault their spin, a pot its wobble, a bell its swing and a
    /// beacon its beam, which their data doesn't carry.
    pub fn load_over(mut self, old: Option<&Self>) -> Self {
        if let (Some(gateway), Some(old)) = (&mut self.gateway, old.and_then(|old| old.gateway)) {
            gateway.teleport_cooldown = old.teleport_cooldown;
        }
        if let (Some(skull), Some(old)) = (&mut self.skull, old.and_then(|old| old.skull)) {
            *skull = old;
        }
        if let (Some(conduit), Some(old)) =
            (&mut self.conduit, old.and_then(|old| old.conduit.as_ref()))
        {
            conduit.keep_ticks(old);
        }
        if let (Some(spawner), Some(old)) =
            (&mut self.spawner, old.and_then(|old| old.spawner.as_ref()))
        {
            spawner.keep_spin(old);
        }
        self.pot_wobble = old.and_then(|old| old.pot_wobble);
        if let (Some(bell), Some(old)) = (&mut self.bell, old.and_then(|old| old.bell)) {
            *bell = old;
        }
        if let (Some(vault), Some(old)) = (&mut self.vault, old.and_then(|old| old.vault.as_ref()))
        {
            vault.spin = old.spin;
            vault.prev_spin = old.prev_spin;
        }
        if let (Some(beacon), Some(old)) =
            (&mut self.beacon, old.and_then(|old| old.beacon.as_ref()))
        {
            beacon.clone_from(old);
        }
        self
    }
}

/// Vanilla `SkullBlockEntity`'s `animationTickCount` and `isAnimating`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SkullAnimation {
    ticks: i32,
    animating: bool,
}

impl SkullAnimation {
    /// `SkullBlockEntity.animation`.
    pub fn tick(&mut self, powered: bool) {
        self.animating = powered;
        if powered {
            self.ticks += 1;
        }
    }

    /// `SkullBlockEntity.getAnimation`.
    pub fn value(self, partial_tick: f32) -> f32 {
        if self.animating {
            self.ticks as f32 + partial_tick
        } else {
            self.ticks as f32
        }
    }
}

/// `BellBlockEntity`'s `ticks`, and its `clickDirection` while `shaking`.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct BellShake {
    ticks: u32,
    direction: Option<Direction>,
}

impl BellShake {
    const DURATION: u32 = 50;

    /// `BellBlockEntity.triggerEvent`: block event 1, its data the 3D
    /// direction the bell was hit from.
    pub fn trigger_event(&mut self, id: u8, data: u8) {
        if id == 1 {
            *self = Self {
                ticks: 0,
                direction: Some(Direction::from_3d(data.into())),
            };
        }
    }

    /// `BellBlockEntity.clientTick`.
    // `showBellParticles` is left out: its colours have no alpha, so vanilla's
    // burst toward nearby raiders is invisible.
    pub fn tick(&mut self) {
        if self.direction.is_some() {
            self.ticks += 1;
        }
        if self.ticks >= Self::DURATION {
            *self = Self::default();
        }
    }

    /// `BellModel.setupAnim`: the body's rotation.
    pub fn rotation(self, partial_tick: f32) -> Vec3 {
        let Some(direction) = self.direction else {
            return Vec3::ZERO;
        };
        let ticks = self.ticks as f32 + partial_tick;
        let swing = mth_sin(ticks / PI) / (4.0 + ticks / 3.0);
        match direction {
            Direction::North => Vec3::new(-swing, 0.0, 0.0),
            Direction::South => Vec3::new(swing, 0.0, 0.0),
            Direction::East => Vec3::new(0.0, 0.0, -swing),
            Direction::West => Vec3::new(0.0, 0.0, swing),
            Direction::Down | Direction::Up => Vec3::ZERO,
        }
    }
}

/// `DecoratedPotBlockEntity.wobbleStartedAtTick` and `lastWobbleStyle`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PotWobble {
    started_at: i64,
    duration: u8,
}

impl PotWobble {
    /// `DecoratedPotBlockEntity.triggerEvent`: block event 1, its data a
    /// `WobbleStyle` ordinal (`POSITIVE` lasts 7 ticks, `NEGATIVE` 10).
    pub fn from_event(action_id: u8, data: u8, game_time: i64) -> Option<Self> {
        let duration = match data {
            0 => 7,
            1 => 10,
            _ => return None,
        };
        (action_id == 1).then_some(Self {
            started_at: game_time,
            duration,
        })
    }

    /// `DecoratedPotRenderer.extractRenderState`'s `wobbleProgress`, then
    /// `submit`'s turn about the block's vertical axis. The render state
    /// never gets the wobble style, so both styles turn this way.
    pub fn angle(self, game_time: i64, partial_tick: f32) -> Option<f32> {
        let progress =
            ((game_time - self.started_at) as f32 + partial_tick) / f32::from(self.duration);
        (0.0..=1.0).contains(&progress).then(|| {
            let turn = mth_sin(-progress * 3.0 * std::f32::consts::PI) * 0.125;
            turn * (1.0 - progress)
        })
    }
}

/// Vanilla `VaultSharedData`'s display item, and `VaultClientData`'s spin.
#[derive(Clone, Debug, Default)]
pub struct VaultDisplay {
    pub item: Option<ItemStackData>,
    spin: f32,
    prev_spin: f32,
}

impl VaultDisplay {
    /// `VaultClientData.ROTATION_SPEED`.
    const ROTATION_SPEED: f32 = 10.0;

    fn from_nbt(nbt: &NbtCompound, registries: &RegistryHolder) -> Self {
        let item = nbt
            .compound("shared_data")
            .and_then(|shared| shared.compound("display_item"))
            .and_then(|item| ItemStack::from_nbt(item, &SessionNames(registries)))
            .and_then(|stack| stack.as_present().cloned());
        Self {
            item,
            ..Self::default()
        }
    }

    /// `updateDisplayItemSpin`.
    pub fn tick(&mut self) {
        self.prev_spin = self.spin;
        self.spin = crate::entity::wrap_degrees(self.spin + Self::ROTATION_SPEED);
    }

    /// `Mth.rotLerp(partialTicks, previousSpin, currentSpin)`, in degrees.
    pub fn spin(&self, partial_tick: f32) -> f32 {
        let delta = crate::entity::wrap_degrees(self.spin - self.prev_spin);
        self.prev_spin + partial_tick * delta
    }
}

/// Vanilla `TheEndGatewayBlockEntity`'s beam timers: `age`, read from its
/// data and ticked on by `beamAnimationTick`, and the `teleportCooldown` its
/// block event starts.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GatewayBeam {
    age: i64,
    teleport_cooldown: i32,
}

impl GatewayBeam {
    const SPAWN_TIME: i64 = 200;
    const COOLDOWN_TIME: i32 = 40;

    fn from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            age: nbt.long("Age").unwrap_or(0),
            teleport_cooldown: 0,
        }
    }

    /// `beamAnimationTick`.
    pub fn tick(&mut self) {
        self.age += 1;
        if self.is_cooling_down() {
            self.teleport_cooldown -= 1;
        }
    }

    /// `triggerEvent`: event 1 starts the cooldown.
    pub fn trigger_event(&mut self, id: u8) {
        if id == 1 {
            self.teleport_cooldown = Self::COOLDOWN_TIME;
        }
    }

    pub fn is_spawning(&self) -> bool {
        self.age < Self::SPAWN_TIME
    }

    pub fn is_cooling_down(&self) -> bool {
        self.teleport_cooldown > 0
    }

    pub fn spawn_percent(&self, partial_tick: f32) -> f32 {
        ((self.age as f32 + partial_tick) / Self::SPAWN_TIME as f32).clamp(0.0, 1.0)
    }

    pub fn cooldown_percent(&self, partial_tick: f32) -> f32 {
        1.0 - ((self.teleport_cooldown as f32 - partial_tick) / Self::COOLDOWN_TIME as f32)
            .clamp(0.0, 1.0)
    }
}

/// Blocks the block-entity pipeline draws in place of chunk geometry. The
/// chunk mesher skips these (their block models are particle-texture-only,
/// which would otherwise fall back to a full cube of that texture); other
/// block-entity blocks either have real block models or placeholder cubes.
pub fn rendered_kind(name: &str) -> Option<BlockEntityKind> {
    match name {
        s if s.ends_with("copper_golem_statue") => Some(BlockEntityKind::CopperGolemStatue),
        "chest" => Some(BlockEntityKind::Chest),
        "trapped_chest" => Some(BlockEntityKind::TrappedChest),
        "ender_chest" => Some(BlockEntityKind::EnderChest),
        // Copper chests share vanilla's `chest` block entity type; the
        // weathering stage only picks the texture.
        s if s.ends_with("copper_chest") => Some(BlockEntityKind::Chest),
        s if s == "shulker_box" || s.ends_with("_shulker_box") => Some(BlockEntityKind::ShulkerBox),
        s if s.ends_with("_banner") => Some(BlockEntityKind::Banner),
        s if SkullKind::from_block(s).is_some() => Some(BlockEntityKind::Skull),
        "decorated_pot" => Some(BlockEntityKind::DecoratedPot),
        "end_portal" => Some(BlockEntityKind::EndPortal),
        "end_gateway" => Some(BlockEntityKind::EndGateway),
        "conduit" => Some(BlockEntityKind::Conduit),
        _ => None,
    }
}

/// Whether the block-entity pipeline draws a block of `kind`. A sign is its
/// to draw only without a block model (assets from before 26.2): the old
/// sign textures alone don't say so, as a resource pack can carry them onto
/// newer assets. The portals are custom geometry (`app::phases::end_portal`).
pub fn drawn_by_pipeline(kind: BlockEntityKind, has_block_model: bool) -> bool {
    !(has_block_model && matches!(kind, BlockEntityKind::Sign | BlockEntityKind::HangingSign))
        && !matches!(
            kind,
            BlockEntityKind::EndPortal | BlockEntityKind::EndGateway
        )
}

/// The block entity a block gets the moment it's placed, before (or without)
/// any data from the server: [`rendered_kind`]'s, signs, whose editor opens
/// on the empty sign the placement made, bells, whose body the pipeline draws
/// inside their block model's frame, and beacons, whose beam the client works
/// out for itself.
fn synthesized_kind(name: &str) -> Option<BlockEntityKind> {
    rendered_kind(name).or_else(|| {
        if name == "bell" {
            Some(BlockEntityKind::Bell)
        } else if name == "beacon" {
            Some(BlockEntityKind::Beacon)
        } else if name.ends_with("_hanging_sign") {
            Some(BlockEntityKind::HangingSign)
        } else {
            name.ends_with("_sign").then_some(BlockEntityKind::Sign)
        }
    })
}

/// Kinds [`synthesized_kind`] makes entries for; used to detect entries
/// gone stale when the block at their position stops mapping to them.
fn is_synthesized(kind: BlockEntityKind) -> bool {
    matches!(
        kind,
        BlockEntityKind::CopperGolemStatue
            | BlockEntityKind::Chest
            | BlockEntityKind::TrappedChest
            | BlockEntityKind::EnderChest
            | BlockEntityKind::ShulkerBox
            | BlockEntityKind::Banner
            | BlockEntityKind::Skull
            | BlockEntityKind::Conduit
            | BlockEntityKind::DecoratedPot
            | BlockEntityKind::Bell
            | BlockEntityKind::Sign
            | BlockEntityKind::HangingSign
            | BlockEntityKind::Beacon
    )
}

/// Sync the client-side entry for `pos` after a block update. The server sends
/// no block-entity data for e.g. a freshly placed chest, so those blocks get
/// an entry synthesized from the block state (vanilla creates the client
/// `BlockEntity` from the state the same way); a position whose block is no
/// longer a block entity drops its stale entry.
pub fn sync_block_entity(
    map: &mut BlockEntities,
    pos: BlockPos,
    block_state_data: &BlockStateData,
) {
    let id = block_state_data.id();
    if let Some(kind) = synthesized_kind(id) {
        if map.get(&pos).is_none_or(|e| e.kind != kind) {
            map.insert(pos, StoredBlockEntity::new(kind, NbtCompound::default()));
        }
    } else if !is_block_entity_block(id) || map.get(&pos).is_some_and(|e| is_synthesized(e.kind)) {
        // A synthesized entry is also stale when the block swaps directly to a
        // different block-entity block (e.g. /setblock chest -> sign).
        map.remove(&pos);
    }
}

/// A level's block entities by column, as vanilla `LevelChunk.blockEntities`
/// holds them: a column loads and unloads without a pass over the rest, and
/// a frame lists only the columns around the camera.
#[derive(Default)]
pub struct BlockEntities {
    columns: HashMap<ChunkPos, HashMap<BlockPos, StoredBlockEntity>>,
}

impl BlockEntities {
    pub fn get(&self, pos: &BlockPos) -> Option<&StoredBlockEntity> {
        self.columns.get(&ChunkPos::containing(*pos))?.get(pos)
    }

    pub fn get_mut(&mut self, pos: &BlockPos) -> Option<&mut StoredBlockEntity> {
        self.columns
            .get_mut(&ChunkPos::containing(*pos))?
            .get_mut(pos)
    }

    pub fn insert(&mut self, pos: BlockPos, entity: StoredBlockEntity) {
        self.columns
            .entry(ChunkPos::containing(pos))
            .or_default()
            .insert(pos, entity);
    }

    pub fn remove(&mut self, pos: &BlockPos) {
        if let Some(column) = self.columns.get_mut(&ChunkPos::containing(*pos)) {
            column.remove(pos);
        }
    }

    pub fn remove_column(&mut self, column: ChunkPos) {
        self.columns.remove(&column);
    }

    /// `Level.tickBlockEntities` for the end gateways, vaults and bells.
    // TODO: `VaultBlockEntity.Client.tick` also emits the idle flame and
    // connection particles and plays the ambient sound.
    pub fn tick_client(&mut self) {
        for entity in self.columns.values_mut().flat_map(HashMap::values_mut) {
            if let Some(gateway) = &mut entity.gateway {
                gateway.tick();
            }
            if let Some(vault) = &mut entity.vault {
                vault.tick();
            }
            if let Some(bell) = &mut entity.bell {
                bell.tick();
            }
        }
    }

    pub fn positions(&self, kind: BlockEntityKind) -> Vec<BlockPos> {
        self.columns
            .values()
            .flatten()
            .filter(|(_, entity)| entity.kind == kind)
            .map(|(pos, _)| *pos)
            .collect()
    }

    /// `Level.tickBlockEntities` for the beacons, which read the level their
    /// own entries are stored in.
    pub fn tick_beacons(
        chunks: &mut ChunkStore,
        table: BlockStateTable,
        tags: &BlockTags,
        game_time: u64,
    ) {
        for pos in chunks.block_entities.positions(BlockEntityKind::Beacon) {
            let Some(mut beacon) = chunks
                .block_entities
                .get_mut(&pos)
                .and_then(|entity| entity.beacon.take())
            else {
                continue;
            };
            let block = table.block_state_data(chunks.get_block_state(pos.x, pos.y, pos.z));
            if block.id() == "beacon" {
                let level = BeaconLevel {
                    chunks,
                    table,
                    tags,
                    game_time,
                };
                beacon.tick(pos, &level);
            }
            if let Some(entity) = chunks.block_entities.get_mut(&pos) {
                entity.beacon = Some(beacon);
            }
        }
    }

    /// `Level.tickBlockEntities` for the mob spawners: each one's
    /// `clientTick`, with the positions of those throwing smoke and flame.
    pub fn tick_spawners(&mut self, players: &[glam::DVec3]) -> Vec<BlockPos> {
        let mut smoking = Vec::new();
        for (pos, entity) in self.columns.values_mut().flat_map(HashMap::iter_mut) {
            if let Some(spawner) = &mut entity.spawner {
                let near = spawner.is_near_player(pos.corner(), players.iter().copied());
                if spawner.tick(near) {
                    smoking.push(*pos);
                }
            }
        }
        smoking
    }

    /// The block entities of every column within `blocks` of `center` on X
    /// and Z: a superset of those within `blocks` of it.
    pub fn near(
        &self,
        center: glam::DVec3,
        blocks: f64,
    ) -> impl Iterator<Item = (&BlockPos, &StoredBlockEntity)> {
        let chunks =
            |at: f64| ((at - blocks).floor() as i32 >> 4)..=((at + blocks).floor() as i32 >> 4);
        let (xs, zs) = (chunks(center.x), chunks(center.z));
        self.columns
            .iter()
            .filter(move |(column, _)| xs.contains(&column.x) && zs.contains(&column.z))
            .flat_map(|(_, entities)| entities)
    }
}

/// Blocks vanilla backs with a block entity. Used to suppress missing-model
/// warnings and to detect stale block-entity map entries; the subset the BE
/// pipeline actually draws is [`rendered_kind`].
pub fn is_block_entity_block(name: &str) -> bool {
    rendered_kind(name).is_some() // chests, copper chests, shulker boxes
        || matches!(
        name,
        // Signs
        | "oak_sign" | "spruce_sign" | "birch_sign" | "jungle_sign" | "acacia_sign" | "dark_oak_sign"
        | "mangrove_sign" | "cherry_sign" | "pale_oak_sign" | "bamboo_sign"
        | "crimson_sign" | "warped_sign"
        | "oak_wall_sign" | "spruce_wall_sign" | "birch_wall_sign" | "jungle_wall_sign"
        | "acacia_wall_sign" | "dark_oak_wall_sign" | "mangrove_wall_sign" | "cherry_wall_sign"
        | "pale_oak_wall_sign" | "bamboo_wall_sign"
        | "crimson_wall_sign" | "warped_wall_sign"
        | "oak_hanging_sign" | "spruce_hanging_sign" | "birch_hanging_sign" | "jungle_hanging_sign"
        | "acacia_hanging_sign" | "dark_oak_hanging_sign" | "mangrove_hanging_sign"
        | "cherry_hanging_sign" | "pale_oak_hanging_sign" | "bamboo_hanging_sign"
        | "crimson_hanging_sign" | "warped_hanging_sign"
        | "oak_wall_hanging_sign" | "spruce_wall_hanging_sign" | "birch_wall_hanging_sign"
        | "jungle_wall_hanging_sign" | "acacia_wall_hanging_sign" | "dark_oak_wall_hanging_sign"
        | "mangrove_wall_hanging_sign" | "cherry_wall_hanging_sign" | "pale_oak_wall_hanging_sign"
        | "bamboo_wall_hanging_sign" | "crimson_wall_hanging_sign" | "warped_wall_hanging_sign"
        // Banners
        | "white_banner" | "orange_banner" | "magenta_banner" | "light_blue_banner"
        | "yellow_banner" | "lime_banner" | "pink_banner" | "gray_banner"
        | "light_gray_banner" | "cyan_banner" | "purple_banner" | "blue_banner"
        | "brown_banner" | "green_banner" | "red_banner" | "black_banner"
        | "white_wall_banner" | "orange_wall_banner" | "magenta_wall_banner" | "light_blue_wall_banner"
        | "yellow_wall_banner" | "lime_wall_banner" | "pink_wall_banner" | "gray_wall_banner"
        | "light_gray_wall_banner" | "cyan_wall_banner" | "purple_wall_banner" | "blue_wall_banner"
        | "brown_wall_banner" | "green_wall_banner" | "red_wall_banner" | "black_wall_banner"
        // Skulls / heads
        | "skeleton_skull" | "skeleton_wall_skull"
        | "wither_skeleton_skull" | "wither_skeleton_wall_skull"
        | "zombie_head" | "zombie_wall_head"
        | "player_head" | "player_wall_head"
        | "creeper_head" | "creeper_wall_head"
        | "dragon_head" | "dragon_wall_head"
        | "piglin_head" | "piglin_wall_head"
        // Misc block entities
        | "conduit" | "decorated_pot" | "end_portal" | "end_gateway"
        | "beacon" | "spawner" | "trial_spawner" | "vault"
        | "brewing_stand" | "lectern" | "campfire" | "soul_campfire"
        | "beehive" | "bee_nest" | "bell" | "suspicious_sand" | "suspicious_gravel"
        | "crafter"
    )
}

/// Vanilla `RenderShape.INVISIBLE`: blocks with no model of their own.
pub fn is_invisible_block(name: &str) -> bool {
    matches!(
        name,
        "air"
            | "cave_air"
            | "void_air"
            | "barrier"
            | "light"
            | "structure_void"
            | "moving_piston"
            | "water"
            | "lava"
            | "bubble_column"
            | "end_portal"
            | "end_gateway"
    )
}

/// 16 dye colors in vanilla `DyeColor` ordinal order.
pub(crate) const DYE_COLOR_NAMES: [&str; 16] = [
    "white",
    "orange",
    "magenta",
    "light_blue",
    "yellow",
    "lime",
    "pink",
    "gray",
    "light_gray",
    "cyan",
    "purple",
    "blue",
    "brown",
    "green",
    "red",
    "black",
];

/// `DyeColor.getTextColor`, by [`DYE_COLOR_NAMES`] index.
const DYE_TEXT_COLORS: [u32; 16] = [
    0xFFFFFF, 0xFF681F, 0xFF00FF, 0x9AC0CD, 0xFFFF00, 0xBFFF00, 0xFF69B4, 0x808080, 0xD3D3D3,
    0x00FFFF, 0xA020F0, 0x0000FF, 0x8B4513, 0x00FF00, 0xFF0000, 0x000000,
];

const BLACK_DYE: usize = 15;

/// Sign `WoodType` names, in the order the block-entity pipeline lists
/// its textures.
pub(crate) const SIGN_WOOD_NAMES: [&str; 12] = [
    "oak", "spruce", "birch", "jungle", "acacia", "dark_oak", "mangrove", "cherry", "pale_oak",
    "bamboo", "crimson", "warped",
];

/// A sign block's shape, from `SignBlock`'s four subclasses.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SignBlock {
    pub hanging: bool,
    /// `WallSignBlock` or `WallHangingSignBlock`.
    pub wall: bool,
    /// A ceiling hanging sign's `attached`: hung by one chain pair from the
    /// middle (`HangingSignBlock.Attachment.CEILING_MIDDLE`).
    pub attached: bool,
    /// Index into [`SIGN_WOOD_NAMES`] (`SignBlock.getWoodType`).
    pub wood: usize,
    /// The yaw its text faces, in degrees: a wall sign's `facing.toYRot()`,
    /// otherwise `RotationSegment.convertToDegrees(rotation)`.
    pub angle: f32,
}

impl SignBlock {
    pub fn of(name: &str, props: &crate::world::block::PropMap) -> Option<Self> {
        let (wood, hanging, wall) = [
            ("_wall_hanging_sign", true, true),
            ("_hanging_sign", true, false),
            ("_wall_sign", false, true),
            ("_sign", false, false),
        ]
        .into_iter()
        .find_map(|(suffix, hanging, wall)| Some((name.strip_suffix(suffix)?, hanging, wall)))?;
        let wood = SIGN_WOOD_NAMES.iter().position(|&w| w == wood)?;
        Some(Self {
            hanging,
            wall,
            attached: props.get("attached") == Some("true"),
            wood,
            angle: attachment_angle(wall, props)?,
        })
    }

    /// `StandingSignRenderer.baseTransformation` and
    /// `HangingSignRenderer.baseTransformation`, block-local.
    pub fn base_transformation(self) -> Mat4 {
        let yaw = Mat4::from_rotation_y((-self.angle).to_radians());
        if self.hanging {
            Mat4::from_translation(Vec3::new(0.5, 0.9375, 0.5))
                * yaw
                * Mat4::from_translation(Vec3::new(0.0, -0.3125, 0.0))
        } else if self.wall {
            Mat4::from_translation(Vec3::splat(0.5))
                * yaw
                * Mat4::from_translation(Vec3::new(0.0, -0.3125, -0.4375))
        } else {
            Mat4::from_translation(Vec3::splat(0.5)) * yaw
        }
    }

    /// The renderers' `bodyTransformation`, from before 26.2 gave signs
    /// block models: where the sign model goes.
    pub fn body_transformation(self) -> Mat4 {
        let scale = if self.hanging { 1.0 } else { 0.6666667 };
        self.base_transformation() * Mat4::from_scale(Vec3::new(scale, -scale, -scale))
    }

    /// Which of the old renderers' models it is: `[standing, wall]`, or a
    /// hanging sign's `[ceiling, ceiling middle, wall]`.
    pub fn model_index(self) -> u32 {
        match (self.hanging, self.wall) {
            (true, true) => 2,
            (true, false) => u32::from(self.attached),
            (false, wall) => u32::from(wall),
        }
    }

    /// `SignBlockEntity.getMaxTextLineWidth`.
    pub fn max_text_line_width(self) -> f32 {
        if self.hanging { 60.0 } else { 90.0 }
    }

    /// `SignBlockEntity.getTextLineHeight`.
    pub fn text_line_height(self) -> f32 {
        if self.hanging { 9.0 } else { 10.0 }
    }
}

/// The yaw a wall block faces out along, `facing.toYRot()`, or a standing
/// one's `RotationSegment.convertToDegrees(rotation)`, in degrees.
fn attachment_angle(wall: bool, props: &crate::world::block::PropMap) -> Option<f32> {
    if wall {
        Some(match props.get("facing")? {
            "south" => 0.0,
            "west" => 90.0,
            "north" => 180.0,
            _ => 270.0,
        })
    } else {
        Some(props.get("rotation")?.parse::<f32>().ok()? * 22.5)
    }
}

/// A skull or head block: `SkullBlock` or `WallSkullBlock`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkullBlock {
    pub kind: SkullKind,
    pub powered: bool,
    wall: bool,
    angle: f32,
}

impl SkullBlock {
    pub fn of(name: &str, props: &PropMap) -> Option<Self> {
        let (kind, wall) = SkullKind::from_block(name)?;
        Some(Self {
            kind,
            powered: props.get("powered") == Some("true"),
            wall,
            angle: attachment_angle(wall, props)?,
        })
    }

    /// Whether `SkullBlock.getTicker` animates it.
    pub fn is_animated(self) -> bool {
        matches!(self.kind, SkullKind::Dragon | SkullKind::Piglin)
    }

    /// `SkullBlockRenderer.TRANSFORMATIONS`, block-local.
    pub fn transformation(self) -> Mat4 {
        let yaw = Mat4::from_rotation_y((-self.angle).to_radians());
        if self.wall {
            Mat4::from_translation(Vec3::new(0.5, 0.25, 0.5))
                * yaw
                * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.25))
                * Mat4::from_scale(Vec3::new(1.0, -1.0, -1.0))
        } else {
            Mat4::from_translation(Vec3::new(0.5, 0.0, 0.5))
                * yaw
                * Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0))
        }
    }
}

/// A banner block: `BannerBlock` or `WallBannerBlock`, in its dye.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BannerBlock {
    pub wall: bool,
    /// Index into [`DYE_COLOR_NAMES`] (`AbstractBannerBlock.getColor`).
    pub color: u8,
    pub angle: f32,
}

impl BannerBlock {
    pub fn of(name: &str, props: &crate::world::block::PropMap) -> Option<Self> {
        let (color, wall) = match name.strip_suffix("_wall_banner") {
            Some(color) => (color, true),
            None => (name.strip_suffix("_banner")?, false),
        };
        Some(Self {
            wall,
            color: DYE_COLOR_NAMES.iter().position(|&n| n == color)? as u8,
            angle: attachment_angle(wall, props)?,
        })
    }

    /// `BannerRenderer.modelTransformation`, block-local.
    pub fn transformation(self) -> Mat4 {
        const SIZE: f32 = 0.6666667;
        Mat4::from_translation(Vec3::new(0.5, 0.0, 0.5))
            * Mat4::from_rotation_y((-self.angle).to_radians())
            * Mat4::from_scale(Vec3::new(SIZE, -SIZE, -SIZE))
    }

    /// `[standing, wall]`.
    pub fn model_index(self) -> u32 {
        u32::from(self.wall)
    }
}

/// `BannerRenderer.extractRenderState`'s `phase`: where in its 100-tick
/// sway a banner at `pos` is.
pub fn banner_phase(pos: BlockPos, game_time: i64, partial_tick: f32) -> f32 {
    let offset = i64::from(pos.x) * 7 + i64::from(pos.y) * 9 + i64::from(pos.z) * 13;
    ((offset + game_time).rem_euclid(100) as f32 + partial_tick) / 100.0
}

/// One of a banner's `BannerPatternLayers`: the pattern's `asset_id` and
/// its dye.
#[derive(Clone, Debug, PartialEq)]
pub struct BannerLayer {
    pub asset_id: String,
    /// Index into [`DYE_COLOR_NAMES`].
    pub color: u8,
}

/// `BannerBlockEntity.loadAdditional`'s `patterns`: each layer's pattern a
/// synced `banner_pattern` entry by name or one sent inline, at most the
/// [`MAX_BANNER_LAYERS`] drawn. A layer that doesn't resolve is skipped.
// TODO: servers before 1.20.5 send `Patterns` with short codes and dye ids,
// which `net::translate` doesn't rewrite yet, so those banners show plain.
pub fn banner_layers(
    nbt: &NbtCompound,
    registries: &crate::net::registry_holder::RegistryHolder,
) -> Vec<BannerLayer> {
    let Some(layers) = nbt.list("patterns").and_then(|list| list.compounds()) else {
        return Vec::new();
    };
    let patterns = registries.get(&BANNER_PATTERN_REGISTRY.into());
    layers
        .iter()
        .filter_map(|layer| {
            let color = layer.string("color")?.to_str();
            let asset_id = match layer.string("pattern") {
                Some(name) => patterns?
                    .map
                    .get(&pomme_registry::Identifier::new(&*name.to_str()))?
                    .string("asset_id")?,
                None => layer.compound("pattern")?.string("asset_id")?,
            };
            Some(BannerLayer {
                asset_id: pomme_registry::Identifier::new(&*asset_id.to_str()).to_string(),
                color: DYE_COLOR_NAMES.iter().position(|&n| n == color)? as u8,
            })
        })
        .take(MAX_BANNER_LAYERS)
        .collect()
}

pub(crate) const BANNER_PATTERN_REGISTRY: &str = "minecraft:banner_pattern";
/// `BannerRenderer.submitPatterns` stops after this many layers.
pub(crate) const MAX_BANNER_LAYERS: usize = 16;

/// A synced `banner_pattern` entry's `asset_id`.
pub(crate) fn banner_pattern_asset(entry: &NbtCompound) -> Identifier {
    let asset_id = entry.string("asset_id").map(|id| id.to_string());
    Identifier::new(asset_id.unwrap_or_default())
}

/// The `asset_id` of a banner item's `pattern`, a reference looked up in
/// `assets` ([`banner_pattern_assets`]).
pub(crate) fn banner_layer_asset<'a>(
    pattern: &'a Holder<BannerPatternKind, DirectBannerPattern>,
    assets: &'a [Identifier],
) -> Option<&'a Identifier> {
    match pattern {
        Holder::Reference(entry) => assets.get(entry.protocol_id() as usize),
        Holder::Direct(direct) => Some(&direct.asset_id),
    }
}

/// The `translation_key` the game's own pattern `id` has.
pub(crate) fn banner_pattern_translation_key(id: &Identifier) -> String {
    format!("block.{}.banner.{}", id.namespace(), id.path())
}

pub(crate) fn banner_pattern_entry_key(entry: &NbtCompound) -> Option<String> {
    entry.string("translation_key").map(|key| key.to_string())
}

/// `BannerPatternLayers.Layer.description`.
pub(crate) fn banner_layer_description(translation_key: &str, color: &str) -> String {
    let key = format!("{translation_key}.{color}");
    lang::translate(&key).map_or_else(|| key.clone(), str::to_owned)
}

/// Each banner pattern's `asset_id`, by protocol id; the game's own where
/// the server syncs no registry.
pub fn banner_pattern_assets(registries: &RegistryHolder) -> Vec<Identifier> {
    match registries.get(&BANNER_PATTERN_REGISTRY.into()) {
        Some(registry) => registry.map.values().map(banner_pattern_asset).collect(),
        None => BannerPatternKindKey::ALL
            .iter()
            .map(|key| key.clone().into_ident())
            .collect(),
    }
}

/// `DecoratedPotRenderer.modelTransformation`, block-local: the model turned
/// about the block's center to face `facing`.
pub fn decorated_pot_transformation(props: &PropMap, wobble: Option<f32>) -> Option<Mat4> {
    let to_y_rot = match props.get("facing")? {
        "south" => 0.0,
        "west" => 90.0,
        "north" => 180.0,
        "east" => 270.0,
        _ => return None,
    };
    let center = Vec3::splat(0.5);
    let about = |rotation: Mat4, pivot: Vec3| {
        Mat4::from_translation(pivot) * rotation * Mat4::from_translation(-pivot)
    };
    let facing = about(
        Mat4::from_rotation_y((180.0f32 - to_y_rot).to_radians()),
        center,
    );
    Some(match wobble {
        Some(angle) => facing * about(Mat4::from_rotation_y(angle), Vec3::new(0.5, 0.0, 0.5)),
        None => facing,
    })
}

/// `DecoratedPotBlockEntity.loadAdditional`'s `sherds` (`PotDecorations.CODEC`,
/// each side an `ItemStackTemplate` by its id alone or in full), as the
/// `asset_id` of each side's pattern (`DecoratedPotRenderer.getSideSprite`)
/// in back, left, right, front order: the side item's
/// `provides_pottery_pattern`, looked up in the connection's registry. A side
/// without one, as a brick has none, is `None`.
// TODO: older servers' form isn't rewritten yet (`net/translate` changelog).
pub fn decorated_pot_patterns(
    nbt: &NbtCompound,
    registries: &crate::net::registry_holder::RegistryHolder,
) -> [Option<String>; 4] {
    let Some(sides) = nbt.compound("sherds") else {
        return Default::default();
    };
    let patterns = registries.get(&DECORATED_POT_PATTERN_REGISTRY.into());
    let item_pattern = |id: &str| {
        let kind: ItemKind = id.parse().ok()?;
        pottery_pattern(&ItemStackData::new(kind, 1))
    };
    ["back", "left", "right", "front"].map(|side| {
        let pattern = match sides.get(side)? {
            NbtTag::String(id) => item_pattern(&id.to_str())?,
            NbtTag::Compound(stack) => match stack
                .compound("components")
                .and_then(|components| components.string("minecraft:provides_pottery_pattern"))
            {
                Some(name) => Identifier::new(&*name.to_str()),
                None => item_pattern(&stack.string("id")?.to_str())?,
            },
            _ => return None,
        };
        let asset_id = patterns?.map.get(&pattern)?.string("asset_id")?;
        Some(Identifier::new(&*asset_id.to_str()).to_string())
    })
}

/// `PROVIDES_POTTERY_PATTERN`: the pattern `stack` puts on a pot's side.
// TODO: read the id by the connection's registry; it is taken as the game's
// own, as the defaults' are (`pomme_item::defaults`).
pub fn pottery_pattern(stack: &ItemStackData) -> Option<Identifier> {
    let id = stack
        .component::<ProvidesPotteryPattern>()?
        .pattern
        .protocol_id();
    let key = DecoratedPotPatternKey::ALL.get(id as usize)?.clone();
    Some(key.into_ident())
}

const DECORATED_POT_PATTERN_REGISTRY: &str = "minecraft:decorated_pot_pattern";

/// A sign's two faces, vanilla `SignBlockEntity.frontText` and `backText`.
#[derive(Clone, Debug, Default)]
pub struct SignTexts {
    pub front: SignText,
    pub back: SignText,
}

impl SignTexts {
    /// `SignBlockEntity.loadAdditional`: a face that fails to decode is
    /// empty.
    fn from_nbt(nbt: &NbtCompound) -> Self {
        let face = |key| {
            nbt.compound(key)
                .and_then(SignText::from_nbt)
                .unwrap_or_default()
        };
        Self {
            front: face("front_text"),
            back: face("back_text"),
        }
    }

    pub fn face(&self, front: bool) -> &SignText {
        if front { &self.front } else { &self.back }
    }

    pub fn face_mut(&mut self, front: bool) -> &mut SignText {
        if front {
            &mut self.front
        } else {
            &mut self.back
        }
    }
}

/// Vanilla `SignText`: one face's lines, dye and glow.
// TODO: `filtered_messages`, shown in place of `messages` when the
// account's text filtering is on.
#[derive(Clone, Debug)]
pub struct SignText {
    pub messages: [Component; 4],
    /// Index into [`DYE_COLOR_NAMES`].
    pub color: usize,
    pub has_glowing_text: bool,
}

impl Default for SignText {
    /// `SignText.EMPTY`.
    fn default() -> Self {
        Self {
            messages: std::array::from_fn(|_| Component::text("")),
            color: BLACK_DYE,
            has_glowing_text: false,
        }
    }
}

impl SignText {
    /// `SignText.CODEC`: four messages, a dye defaulting to black and the
    /// glow flag.
    // TODO: servers before 1.20.5 send each message as a JSON string, which
    // `net::translate` doesn't rewrite yet, so those show as literal text.
    fn from_nbt(nbt: &NbtCompound) -> Option<Self> {
        let messages = list_elements(nbt.list("messages")?)
            .iter()
            .map(|tag| Component::from_nbt_tag(tag).ok())
            .collect::<Option<Vec<_>>>()?
            .try_into()
            .ok()?;
        let color = match nbt.string("color") {
            Some(name) => DYE_COLOR_NAMES.iter().position(|&n| n == name.to_str())?,
            None => BLACK_DYE,
        };
        Some(Self {
            messages,
            color,
            has_glowing_text: nbt.byte("has_glowing_text").is_some_and(|b| b != 0),
        })
    }

    /// `getColor().getTextColor()`.
    pub fn text_color(&self) -> u32 {
        DYE_TEXT_COLORS[self.color]
    }

    pub fn is_black(&self) -> bool {
        self.color == BLACK_DYE
    }

    /// `AbstractSignRenderer.getDarkColor`.
    pub fn dark_color(&self) -> u32 {
        if self.is_black() && self.has_glowing_text {
            return 0xF0EBCC;
        }
        let scale = |shift: u32| (((self.text_color() >> shift) & 0xFF) as f32 * 0.4) as u32;
        scale(16) << 16 | scale(8) << 8 | scale(0)
    }

    /// The colour its text is written in, the screen's `textColor`: the dye
    /// when glowing, else the dark colour.
    pub fn ink_color(&self) -> u32 {
        if self.has_glowing_text {
            self.text_color()
        } else {
            self.dark_color()
        }
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;
    use simdnbt::owned::{NbtList, NbtTag};

    use super::*;
    use crate::chat_component::ComponentText;
    use crate::renderer::block_entity_model::{bake_skull_model, part_named, skull_pose};

    /// A gateway's data sets its age; new data keeps the cooldown its block
    /// event started, which ticks down as the age ticks up.
    #[test]
    fn gateway_beam_loads_its_age_and_keeps_its_cooldown() {
        let mut nbt = NbtCompound::default();
        nbt.insert("Age", NbtTag::Long(150));
        let gateway = |nbt| StoredBlockEntity::new(BlockEntityKind::EndGateway, nbt);
        let mut old = gateway(NbtCompound::default());
        let beam = old.gateway.as_mut().unwrap();
        beam.trigger_event(1);
        beam.tick();
        assert_eq!(
            *beam,
            GatewayBeam {
                age: 1,
                teleport_cooldown: 39,
            }
        );
        let loaded = gateway(nbt).load_over(Some(&old)).gateway.unwrap();
        assert_eq!(
            loaded,
            GatewayBeam {
                age: 150,
                teleport_cooldown: 39,
            }
        );
        assert!(loaded.is_spawning() && loaded.is_cooling_down());
    }

    #[test]
    fn native_beds_are_modeled_blocks_not_block_entities() {
        assert!(!is_block_entity_block("red_bed"));
        assert!(!is_block_entity_block("white_bed"));
        assert!(rendered_kind("red_bed").is_none());
    }

    fn face(messages: Vec<NbtTag>, extra: Vec<(&str, NbtTag)>) -> NbtCompound {
        let mut face = NbtCompound::new();
        face.insert("messages", NbtTag::List(NbtList::from(messages)));
        for (key, tag) in extra {
            face.insert(key, tag);
        }
        face
    }

    fn string(s: &str) -> NbtTag {
        NbtTag::String(s.into())
    }

    #[test]
    fn sign_text_reads_messages_dye_and_glow() {
        let mut styled = NbtCompound::new();
        styled.insert("text", string("Gold"));
        styled.insert("color", string("gold"));
        let mut nbt = NbtCompound::new();
        nbt.insert(
            "front_text",
            NbtTag::Compound(face(
                vec![
                    string("Hello"),
                    NbtTag::Compound(styled),
                    string(""),
                    string(""),
                ],
                vec![
                    ("color", string("red")),
                    ("has_glowing_text", NbtTag::Byte(1)),
                ],
            )),
        );
        let texts = SignTexts::from_nbt(&nbt);
        let front = &texts.front;
        assert_eq!(front.messages[0].plain_text(), "Hello");
        assert_eq!(front.messages[1].plain_text(), "Gold");
        assert_eq!(front.text_color(), 0xFF0000);
        assert!(front.has_glowing_text);
        assert_eq!(front.ink_color(), 0xFF0000);
        // The back face is missing, so empty and black.
        assert!(
            texts
                .back
                .messages
                .iter()
                .all(|m| m.plain_text().is_empty())
        );
        assert!(texts.back.is_black());
    }

    #[test]
    fn a_sign_face_that_fails_to_decode_is_empty() {
        let mut nbt = NbtCompound::new();
        // Three lines where the codec wants four.
        let short = face(vec![string("a"), string("b"), string("c")], Vec::new());
        nbt.insert("front_text", NbtTag::Compound(short));
        let unknown_dye = face(vec![string("a"); 4], vec![("color", string("teal"))]);
        nbt.insert("back_text", NbtTag::Compound(unknown_dye));
        let texts = SignTexts::from_nbt(&nbt);
        assert!(texts.front.messages[0].plain_text().is_empty());
        assert!(texts.back.messages[0].plain_text().is_empty());
    }

    #[test]
    fn dark_color_scales_the_dye_or_lights_glowing_black() {
        let text = |color, glowing| SignText {
            color,
            has_glowing_text: glowing,
            ..SignText::default()
        };
        // Red, 0xFF0000, at 0.4.
        assert_eq!(text(14, false).dark_color(), 0x660000);
        assert_eq!(text(14, false).ink_color(), 0x660000);
        // Light blue, 0x9AC0CD, truncating per channel.
        assert_eq!(text(3, false).dark_color(), 0x3D4C52);
        assert_eq!(text(BLACK_DYE, false).dark_color(), 0x000000);
        assert_eq!(text(BLACK_DYE, true).dark_color(), 0xF0EBCC);
    }

    #[test]
    fn banner_blocks_by_name() {
        let props = |pairs| crate::world::block::PropMap::from_pairs(pairs);
        let standing = BannerBlock::of("light_blue_banner", &props(vec![("rotation", "6")]));
        let standing = standing.unwrap();
        assert_eq!(
            (standing.wall, standing.color, standing.angle),
            (false, 3, 135.0)
        );
        let wall = BannerBlock::of("black_wall_banner", &props(vec![("facing", "west")])).unwrap();
        assert_eq!((wall.wall, wall.color, wall.angle), (true, 15, 90.0));
        assert_eq!(wall.model_index(), 1);
        assert!(BannerBlock::of("red_bed", &props(vec![])).is_none());
    }

    #[test]
    fn a_banner_sways_over_100_ticks_from_its_position() {
        let pos = BlockPos::new(1, 2, 3);
        // 7 + 18 + 39 = 64 ticks into the sway at game time 0.
        assert_eq!(banner_phase(pos, 0, 0.5), 64.5 / 100.0);
        assert_eq!(banner_phase(pos, 40, 0.0), 4.0 / 100.0);
        assert_eq!(banner_phase(BlockPos::new(-1, 0, 0), 0, 0.0), 93.0 / 100.0);
    }

    #[test]
    fn banner_layers_resolve_named_and_inline_patterns() {
        let mut registries = crate::net::registry_holder::RegistryHolder::default();
        let mut creeper = NbtCompound::new();
        creeper.insert("asset_id", string("minecraft:creeper"));
        registries.append(
            BANNER_PATTERN_REGISTRY.into(),
            vec![("minecraft:creeper".into(), Some(creeper))],
        );
        let layer = |pattern: NbtTag, color: &str| {
            let mut layer = NbtCompound::new();
            layer.insert("pattern", pattern);
            layer.insert("color", string(color));
            layer
        };
        let mut inline = NbtCompound::new();
        inline.insert("asset_id", string("custom:wave"));
        let mut nbt = NbtCompound::new();
        nbt.insert(
            "patterns",
            NbtTag::List(NbtList::from(vec![
                layer(string("minecraft:creeper"), "black"),
                layer(NbtTag::Compound(inline), "lime"),
                // Not in the registry: skipped.
                layer(string("minecraft:unknown"), "red"),
            ])),
        );
        let layers = banner_layers(&nbt, &registries);
        let named = |asset_id: &str, color| BannerLayer {
            asset_id: asset_id.into(),
            color,
        };
        assert_eq!(
            layers,
            [named("minecraft:creeper", 15), named("custom:wave", 5)]
        );
        assert!(banner_layers(&NbtCompound::new(), &registries).is_empty());
    }

    #[test]
    fn a_decorated_pot_turns_about_its_center_to_face_away() {
        let props = |facing| crate::world::block::PropMap::from_pairs(vec![("facing", facing)]);
        let turn = |facing| decorated_pot_transformation(&props(facing), None).unwrap();
        let center = Vec3::splat(0.5);
        for facing in ["north", "east", "south", "west"] {
            assert!(
                turn(facing)
                    .transform_point3(center)
                    .abs_diff_eq(center, 1e-6)
            );
        }
        assert_eq!(
            turn("south").transform_point3(Vec3::ZERO).round(),
            Vec3::new(1.0, 0.0, 1.0)
        );
        assert_eq!(
            turn("north").transform_point3(Vec3::ZERO).round(),
            Vec3::ZERO
        );
        assert!(decorated_pot_transformation(&props("up"), None).is_none());
    }

    #[test]
    fn a_bell_swings_for_fifty_ticks_away_from_its_hit() {
        let mut bell = BellShake::default();
        bell.tick();
        assert_eq!(bell.rotation(0.5), Vec3::ZERO);
        bell.trigger_event(0, 2);
        assert_eq!(bell, BellShake::default());
        bell.trigger_event(1, 2);
        bell.tick();
        let north = bell.rotation(0.0);
        assert!(north.x < 0.0 && north.z == 0.0);
        bell.trigger_event(1, 4);
        bell.tick();
        assert_eq!(bell.rotation(0.0), Vec3::new(0.0, 0.0, -north.x));
        for _ in 0..48 {
            bell.tick();
        }
        assert_ne!(bell.rotation(0.0), Vec3::ZERO);
        bell.tick();
        assert_eq!(bell, BellShake::default());
    }

    #[test]
    fn a_pot_wobbles_for_its_style_s_ticks_and_settles() {
        let wobble = PotWobble::from_event(1, 1, 100).unwrap();
        assert_eq!(wobble.angle(100, 0.0), Some(0.0));
        assert!(wobble.angle(103, 0.0).is_some_and(|angle| angle != 0.0));
        assert_eq!(wobble.angle(111, 0.0), None);
        assert_eq!(PotWobble::from_event(1, 0, 0).unwrap().angle(8, 0.0), None);
        assert!(PotWobble::from_event(1, 2, 0).is_none());
        assert!(PotWobble::from_event(0, 0, 0).is_none());
    }

    /// Each side's pattern is its item's, or the one its components name,
    /// drawn with the `asset_id` the connection's registry gives it.
    #[test]
    fn decorated_pot_sides_take_their_pattern_s_asset() {
        let mut registries = crate::net::registry_holder::RegistryHolder::default();
        let pattern = |asset: &str| {
            let mut data = NbtCompound::new();
            data.insert("asset_id", NbtTag::String(asset.into()));
            Some(data)
        };
        registries.append(
            DECORATED_POT_PATTERN_REGISTRY.into(),
            vec![
                (
                    "minecraft:angler".into(),
                    pattern("minecraft:angler_pottery_pattern"),
                ),
                ("minecraft:heart".into(), pattern("custom:hearts")),
            ],
        );
        let item = |id: &str| {
            let mut stack = NbtCompound::new();
            stack.insert("id", NbtTag::String(id.into()));
            stack
        };
        let mut patched = item("minecraft:brick");
        let mut components = NbtCompound::new();
        components.insert(
            "minecraft:provides_pottery_pattern",
            NbtTag::String("minecraft:heart".into()),
        );
        patched.insert("components", NbtTag::Compound(components));
        let mut sides = NbtCompound::new();
        sides.insert(
            "back",
            NbtTag::String("minecraft:angler_pottery_sherd".into()),
        );
        sides.insert("left", NbtTag::Compound(item("minecraft:brick")));
        sides.insert("right", NbtTag::Compound(patched));
        let mut nbt = NbtCompound::new();
        nbt.insert("sherds", NbtTag::Compound(sides));

        assert_eq!(
            decorated_pot_patterns(&nbt, &registries),
            [
                Some("minecraft:angler_pottery_pattern".to_owned()),
                None,
                Some("custom:hearts".to_owned()),
                None,
            ]
        );
        assert_eq!(
            decorated_pot_patterns(&NbtCompound::new(), &registries),
            [None, None, None, None]
        );
    }

    #[test]
    fn sign_blocks_by_name() {
        let props = |pairs| crate::world::block::PropMap::from_pairs(pairs);
        let standing = SignBlock::of("dark_oak_sign", &props(vec![("rotation", "4")])).unwrap();
        assert_eq!(
            standing,
            SignBlock {
                hanging: false,
                wall: false,
                attached: false,
                wood: 5,
                angle: 90.0,
            }
        );
        let wall = SignBlock::of("spruce_wall_sign", &props(vec![("facing", "north")])).unwrap();
        assert!(wall.wall && !wall.hanging);
        assert_eq!((wall.wood, wall.angle), (1, 180.0));
        let hanging = SignBlock::of(
            "pale_oak_wall_hanging_sign",
            &props(vec![("facing", "west")]),
        )
        .unwrap();
        assert!(hanging.wall && hanging.hanging);
        assert_eq!((hanging.wood, hanging.angle), (8, 90.0));
        assert_eq!(hanging.max_text_line_width(), 60.0);
        assert_eq!(hanging.text_line_height(), 9.0);
        assert!(SignBlock::of("oak_planks", &props(Vec::new())).is_none());
    }

    #[test]
    fn a_sign_with_a_block_model_is_left_to_the_mesher() {
        for kind in [BlockEntityKind::Sign, BlockEntityKind::HangingSign] {
            assert!(drawn_by_pipeline(kind, false));
            assert!(!drawn_by_pipeline(kind, true));
        }
        assert!(drawn_by_pipeline(BlockEntityKind::Chest, true));
    }

    #[test]
    fn a_sign_picks_its_old_model_and_where_it_goes() {
        let sign = |name, pairs| {
            SignBlock::of(name, &crate::world::block::PropMap::from_pairs(pairs)).unwrap()
        };
        let models = [
            ("oak_sign", vec![("rotation", "0")], 0),
            ("oak_wall_sign", vec![("facing", "south")], 1),
            (
                "oak_hanging_sign",
                vec![("rotation", "0"), ("attached", "false")],
                0,
            ),
            (
                "oak_hanging_sign",
                vec![("rotation", "0"), ("attached", "true")],
                1,
            ),
            ("oak_wall_hanging_sign", vec![("facing", "south")], 2),
        ];
        for (name, properties, model) in models {
            assert_eq!(sign(name, properties).model_index(), model, "{name}");
        }

        // The model's origin, and a point one model unit up, which the
        // renderers' flip sends down.
        let at = |block: SignBlock, y: f32| {
            block
                .body_transformation()
                .transform_point3(Vec3::new(0.0, y, 0.0))
        };
        let standing = sign("oak_sign", vec![("rotation", "0")]);
        assert_eq!(at(standing, 0.0), Vec3::splat(0.5));
        assert!((at(standing, 1.0).y - (0.5 - 0.6666667)).abs() < 1.0e-6);
        // Facing south, a wall sign sits back against the block behind it.
        let wall = sign("oak_wall_sign", vec![("facing", "south")]);
        assert_eq!(at(wall, 0.0), Vec3::new(0.5, 0.1875, 0.0625));
        let hanging = sign(
            "oak_hanging_sign",
            vec![("rotation", "0"), ("attached", "false")],
        );
        assert_eq!(at(hanging, 0.0), Vec3::new(0.5, 0.625, 0.5));
    }

    #[test]
    fn skull_blocks_by_name() {
        let props = PropMap::from_pairs;
        let ground = props(vec![("rotation", "0"), ("powered", "true")]);
        let wall = props(vec![("facing", "north")]);
        let skull = SkullBlock::of("piglin_head", &ground).unwrap();
        assert_eq!((skull.kind, skull.powered), (SkullKind::Piglin, true));
        assert!(skull.is_animated());
        let skull = SkullBlock::of("wither_skeleton_wall_skull", &wall).unwrap();
        assert_eq!(
            (skull.kind, skull.powered),
            (SkullKind::WitherSkeleton, false)
        );
        assert!(!skull.is_animated());
        assert!(SkullBlock::of("dragon_wall_head", &wall).is_some_and(SkullBlock::is_animated));
        assert!(SkullBlock::of("piston_head", &ground).is_none());
        assert!(SkullBlock::of("wither_skeleton_wall_skull", &ground).is_none());
        assert_eq!(
            rendered_kind("zombie_wall_head"),
            Some(BlockEntityKind::Skull)
        );
        assert_eq!(rendered_kind("piston_head"), None);
    }

    #[test]
    fn a_skull_stands_on_the_floor_or_hangs_off_a_wall() {
        let check = |name, prop, point, expected: Vec3| {
            let at = SkullBlock::of(name, &PropMap::from_pairs(vec![prop]))
                .unwrap()
                .transformation()
                .transform_point3(point);
            assert!((at - expected).length() < 1.0e-6, "{name} {prop:?}: {at}");
        };
        let (ground, wall) = ("creeper_head", "creeper_wall_head");
        let origin = Vec3::ZERO;
        check(ground, ("rotation", "0"), origin, Vec3::new(0.5, 0.0, 0.5));
        check(
            ground,
            ("rotation", "0"),
            Vec3::Y,
            Vec3::new(0.5, -1.0, 0.5),
        );
        // A quarter turn carries the model's front from +Z to -X.
        check(
            ground,
            ("rotation", "4"),
            Vec3::Z,
            Vec3::new(-0.5, 0.0, 0.5),
        );
        // The model's face is its -Z side, which points off the wall.
        check(
            wall,
            ("facing", "south"),
            origin,
            Vec3::new(0.5, 0.25, 0.25),
        );
        check(
            wall,
            ("facing", "south"),
            -Vec3::Z,
            Vec3::new(0.5, 0.25, 1.25),
        );
        check(wall, ("facing", "east"), origin, Vec3::new(0.25, 0.25, 0.5));
        check(
            wall,
            ("facing", "east"),
            -Vec3::Z,
            Vec3::new(1.25, 0.25, 0.5),
        );
    }

    #[test]
    fn a_skull_animates_only_while_powered() {
        let mut skull = SkullAnimation::default();
        skull.tick(true);
        skull.tick(true);
        assert_eq!(skull.value(0.5), 2.5);
        skull.tick(false);
        assert_eq!(skull.value(0.5), 2.0);
    }

    #[test]
    fn a_dragon_head_opens_its_jaw_and_a_piglin_head_flaps_its_ears() {
        let pose = |kind, name, animation| {
            let model = bake_skull_model(kind);
            let part = part_named(&model, name).unwrap();
            skull_pose(&model, animation)
                .rotation
                .into_iter()
                .find_map(|(i, rotation)| (i == part).then_some(rotation))
        };
        assert_eq!(
            pose(SkullKind::Dragon, "jaw", 0.0),
            Some(Vec3::new(0.2, 0.0, 0.0))
        );
        let open = pose(SkullKind::Dragon, "jaw", 2.5).unwrap();
        assert!((open.x - 0.4).abs() < 1.0e-6);
        let ears = |animation| pose(SkullKind::Piglin, "left_ear", animation).unwrap().z;
        assert!((ears(0.0) + 0.7).abs() < 1.0e-6);
        assert_ne!(ears(0.0), ears(3.0));
        assert_eq!(pose(SkullKind::Creeper, "head", 3.0), None);
    }

    #[test]
    fn a_placed_sign_gets_an_empty_entry_until_its_data_arrives() {
        let table = crate::world::block::BlockStateTable::native();
        let mut map = BlockEntities::default();
        let pos = BlockPos::new(0, 0, 0);
        let state = table.find_state("oak_sign", &[("rotation", "0")]);
        sync_block_entity(&mut map, pos, table.block_state_data(state));
        let entry = map.get(&pos).unwrap();
        assert_eq!(entry.kind, BlockEntityKind::Sign);
        assert!(entry.sign.is_some());
    }

    #[test]
    fn block_entities_are_found_and_dropped_by_column() {
        let entity = || StoredBlockEntity::new(BlockEntityKind::Chest, NbtCompound::default());
        let (here, next_column, far) = (
            BlockPos::new(-1, 70, 15),
            BlockPos::new(0, 70, 15),
            BlockPos::new(200, 70, 0),
        );
        let mut map = BlockEntities::default();
        for pos in [here, next_column, far] {
            map.insert(pos, entity());
        }
        let near = |map: &BlockEntities| {
            let mut found: Vec<BlockPos> = map
                .near(glam::DVec3::new(0.5, 70.0, 0.5), 64.0)
                .map(|(pos, _)| *pos)
                .collect();
            found.sort_by_key(|pos| pos.x);
            found
        };
        assert_eq!(near(&map), [here, next_column]);

        map.remove_column(ChunkPos::containing(here));
        assert_eq!(near(&map), [next_column]);
        assert!(map.get(&here).is_none() && map.get(&far).is_some());
        map.remove(&next_column);
        assert!(near(&map).is_empty());
    }

    fn vault_nbt(item: NbtCompound) -> NbtCompound {
        let mut shared = NbtCompound::default();
        shared.insert("display_item", NbtTag::Compound(item));
        let mut nbt = NbtCompound::default();
        nbt.insert("shared_data", NbtTag::Compound(shared));
        nbt
    }

    /// A vault shows its display item, keeps its spin through new data, and
    /// shows nothing for a missing item.
    #[test]
    fn vault_loads_its_display_item_and_keeps_its_spin() {
        let mut item = NbtCompound::default();
        item.insert("id", NbtTag::String("minecraft:diamond".into()));
        item.insert("count", NbtTag::Int(3));
        let vault = |nbt| StoredBlockEntity::new(BlockEntityKind::Vault, nbt);

        let modern = vault(vault_nbt(item));
        let stack = modern.vault.as_ref().unwrap().item.as_ref().unwrap();
        assert_eq!((stack.kind, stack.count), (ItemKind::Diamond, 3));
        assert!(vault(NbtCompound::default()).vault.unwrap().item.is_none());

        let mut old = vault(NbtCompound::default());
        let spinning = old.vault.as_mut().unwrap();
        spinning.tick();
        spinning.tick();
        let reloaded = modern.load_over(Some(&old));
        let display = reloaded.vault.unwrap();
        assert!(display.item.is_some());
        assert_eq!(display.spin(0.0), 10.0);
        assert_eq!(display.spin(1.0), 20.0);
    }

    /// `Mth.rotLerp` takes the short way round the wrap at 180 degrees.
    #[test]
    fn vault_spin_wraps_around() {
        let mut display = VaultDisplay::default();
        for _ in 0..18 {
            display.tick();
        }
        assert_eq!(display.spin(0.5), 175.0);
        assert_eq!(display.spin(1.0), 180.0);
    }

    /// A display item's components resolve against the connection's registry,
    /// where an enchantment's id is its place.
    #[test]
    fn vault_display_item_keeps_its_components() {
        use pomme_item::components::StoredEnchantments;
        use pomme_registry::DataRegistry;
        use pomme_registry::data::Enchantment;

        let mut registries = RegistryHolder::default();
        registries.append(
            "minecraft:enchantment".into(),
            vec![
                ("minecraft:protection".into(), Some(NbtCompound::new())),
                ("minecraft:sharpness".into(), Some(NbtCompound::new())),
            ],
        );
        let mut levels = NbtCompound::default();
        levels.insert("minecraft:sharpness", NbtTag::Int(2));
        let mut components = NbtCompound::default();
        components.insert("minecraft:stored_enchantments", NbtTag::Compound(levels));
        let mut item = NbtCompound::default();
        item.insert("id", NbtTag::String("minecraft:enchanted_book".into()));
        item.insert("count", NbtTag::Int(1));
        item.insert("components", NbtTag::Compound(components));

        let vault = StoredBlockEntity::loaded(BlockEntityKind::Vault, vault_nbt(item), &registries);
        let stack = vault.vault.unwrap().item.unwrap();
        let stored = stack.component::<StoredEnchantments>().unwrap();
        assert_eq!(stored.levels, [(Enchantment::new_raw(1), 2)]);
    }
}
