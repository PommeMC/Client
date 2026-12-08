use std::collections::HashMap;

use glam::{Mat4, Vec3};
use pomme_item::ItemStackData;
use pomme_item::components::stack_from_nbt;
use pomme_registry::builtin::BlockEntityKind;
use pomme_registry::data::Enchantment;
use pomme_registry::{DataRegistry, Identifier};
use simdnbt::owned::NbtCompound;

use crate::chat_component::{Component, list_elements};
use crate::net::registry_holder::RegistryHolder;
use crate::position::{BlockPos, ChunkPos};
use crate::renderer::block_entity_model::SkullKind;
use crate::ui::common::HeadProfile;
use crate::world::block::BlockStateData;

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
    /// A vault's display item and its spin.
    pub vault: Option<VaultDisplay>,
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
        let vault =
            (kind == BlockEntityKind::Vault).then(|| VaultDisplay::from_nbt(&nbt, registries));
        Self {
            kind,
            nbt,
            sign,
            gateway,
            skull,
            owner,
            vault,
        }
    }

    /// `BlockEntity.loadWithComponents` on the entity already at its
    /// position: a gateway keeps its cooldown, a skull its animation and a
    /// vault its spin, which their data doesn't carry.
    pub fn load_over(mut self, old: Option<&Self>) -> Self {
        if let (Some(gateway), Some(old)) = (&mut self.gateway, old.and_then(|old| old.gateway)) {
            gateway.teleport_cooldown = old.teleport_cooldown;
        }
        if let (Some(skull), Some(old)) = (&mut self.skull, old.and_then(|old| old.skull)) {
            *skull = old;
        }
        if let (Some(vault), Some(old)) = (&mut self.vault, old.and_then(|old| old.vault.as_ref()))
        {
            vault.spin = old.spin;
            vault.prev_spin = old.prev_spin;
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
        let enchantments = |name: &Identifier| {
            registries
                .index_of(&ENCHANTMENT_REGISTRY.into(), name)
                .map(Enchantment::new_raw)
        };
        let item = nbt
            .compound("shared_data")
            .and_then(|shared| shared.compound("display_item"))
            .and_then(|item| stack_from_nbt(item, &enchantments));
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
        "chest" => Some(BlockEntityKind::Chest),
        "trapped_chest" => Some(BlockEntityKind::TrappedChest),
        "ender_chest" => Some(BlockEntityKind::EnderChest),
        // Copper chests share vanilla's `chest` block entity type; the
        // weathering stage only picks the texture.
        s if s.ends_with("copper_chest") => Some(BlockEntityKind::Chest),
        s if s == "shulker_box" || s.ends_with("_shulker_box") => Some(BlockEntityKind::ShulkerBox),
        s if s.ends_with("_banner") => Some(BlockEntityKind::Banner),
        s if SkullKind::from_block(s).is_some() => Some(BlockEntityKind::Skull),
        "end_portal" => Some(BlockEntityKind::EndPortal),
        "end_gateway" => Some(BlockEntityKind::EndGateway),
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
/// any data from the server: [`rendered_kind`]'s, and signs, whose editor
/// opens on the empty sign the placement made.
fn synthesized_kind(name: &str) -> Option<BlockEntityKind> {
    rendered_kind(name).or_else(|| {
        if name.ends_with("_hanging_sign") {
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
        BlockEntityKind::Chest
            | BlockEntityKind::TrappedChest
            | BlockEntityKind::EnderChest
            | BlockEntityKind::ShulkerBox
            | BlockEntityKind::Banner
            | BlockEntityKind::Skull
            | BlockEntityKind::Sign
            | BlockEntityKind::HangingSign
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

    /// `Level.tickBlockEntities` for the end gateways and vaults, the only
    /// ones the client ticks here.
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
        }
    }

    /// `SkullBlock.getTicker`'s `SkullBlockEntity.animation` on each skull
    /// `powered` lists, as `(position, whether its block is powered)`.
    pub fn tick_skulls(&mut self, powered: impl IntoIterator<Item = (BlockPos, bool)>) {
        for (pos, powered) in powered {
            if let Some(skull) = self.get_mut(&pos).and_then(|entity| entity.skull.as_mut()) {
                skull.tick(powered);
            }
        }
    }

    pub fn skull_positions(&self) -> impl Iterator<Item = &BlockPos> {
        self.columns
            .values()
            .flatten()
            .filter(|(_, entity)| entity.skull.is_some())
            .map(|(pos, _)| pos)
    }

    /// The block entities of every column within `blocks` of `center` on X
    /// and Z: a superset of those within `blocks` of it.
    pub fn near(
        &self,
        center: glam::DVec3,
        blocks: f64,
    ) -> impl Iterator<Item = (&BlockPos, &StoredBlockEntity)> {
        let chunks = move |at: f64| {
            ((at - blocks).floor() as i32 >> 4)..=((at + blocks).floor() as i32 >> 4)
        };
        chunks(center.x)
            .flat_map(move |x| chunks(center.z).map(move |z| ChunkPos::new(x, z)))
            .filter_map(|column| self.columns.get(&column))
            .flatten()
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
    transformation: Mat4,
}

impl SkullBlock {
    pub fn of(name: &str, props: &crate::world::block::PropMap) -> Option<Self> {
        let (kind, wall) = SkullKind::from_block(name)?;
        let placement = if wall {
            let (step_x, step_z, opposite_yaw) = match props.get("facing")? {
                "north" => (0.0, -1.0, 0.0),
                "south" => (0.0, 1.0, 180.0),
                "west" => (-1.0, 0.0, 270.0),
                _ => (1.0, 0.0, 90.0),
            };
            Mat4::from_translation(Vec3::new(0.5 - step_x * 0.25, 0.25, 0.5 - step_z * 0.25))
                * Mat4::from_rotation_y(-f32::to_radians(opposite_yaw))
        } else {
            let degrees = props.get("rotation")?.parse::<f32>().ok()? * 22.5;
            Mat4::from_translation(Vec3::new(0.5, 0.0, 0.5))
                * Mat4::from_rotation_y(-degrees.to_radians())
        };
        Some(Self {
            kind,
            powered: props.get("powered") == Some("true"),
            transformation: placement * Mat4::from_scale(Vec3::new(-1.0, -1.0, 1.0)),
        })
    }

    /// Whether `SkullBlock.getTicker` animates it.
    pub fn is_animated(self) -> bool {
        matches!(self.kind, SkullKind::Dragon | SkullKind::Piglin)
    }

    /// `SkullBlockRenderer.TRANSFORMATIONS`, block-local.
    pub fn transformation(self) -> Mat4 {
        self.transformation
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
/// synced `banner_pattern` entry by name or one sent inline, at most the 16
/// `BannerRenderer` draws. A layer that doesn't resolve is skipped.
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
        .take(16)
        .collect()
}

const BANNER_PATTERN_REGISTRY: &str = "minecraft:banner_pattern";
const ENCHANTMENT_REGISTRY: &str = "minecraft:enchantment";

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
    use crate::renderer::block_entity_model::{bake_skull_model, skull_pose};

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
        let props = |pairs| crate::world::block::PropMap::from_pairs(pairs);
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
        let props = |pairs| crate::world::block::PropMap::from_pairs(pairs);
        let at = |name, pairs, point| {
            SkullBlock::of(name, &props(pairs))
                .unwrap()
                .transformation()
                .transform_point3(point)
        };
        let up = Vec3::new(0.0, 1.0, 0.0);
        let front = Vec3::new(0.0, 0.0, 1.0);
        assert_eq!(
            at("creeper_head", vec![("rotation", "0")], Vec3::ZERO),
            Vec3::new(0.5, 0.0, 0.5)
        );
        assert_eq!(
            at("creeper_head", vec![("rotation", "0")], up),
            Vec3::new(0.5, -1.0, 0.5)
        );
        // Rotation 4 is a quarter turn, which carries the model's front from +Z to -X.
        let turned = at("creeper_head", vec![("rotation", "4")], front);
        assert!(
            (turned - Vec3::new(-0.5, 0.0, 0.5)).length() < 1.0e-6,
            "{turned}"
        );
        // A wall head sits a quarter block off the wall it hangs on, its face out.
        assert_eq!(
            at("creeper_wall_head", vec![("facing", "south")], Vec3::ZERO),
            Vec3::new(0.5, 0.25, 0.25)
        );
        assert_eq!(
            at("creeper_wall_head", vec![("facing", "east")], Vec3::ZERO),
            Vec3::new(0.25, 0.25, 0.5)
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
            let part = model
                .parts
                .iter()
                .position(|part| part.name == name)
                .unwrap();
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

        let mut registries = RegistryHolder::default();
        registries.append(
            ENCHANTMENT_REGISTRY.into(),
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
