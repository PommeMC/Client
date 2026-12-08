//! Item uses whose sound the server broadcasts to everyone but the user, so
//! the client plays them itself: buckets, flint and steel.

use glam::DVec3;
use pomme_registry::builtin::ItemKind;

use super::interaction::{BlockHitResult, clip_shape, play_block_sound, play_sound};
use crate::audio::{AudioEngine, CATEGORY_BLOCKS, CATEGORY_NEUTRAL, CATEGORY_PLAYERS};
use crate::entity::components::Position;
use crate::physics::block_shape::{LocalBox, outline_shape_holding_data};
use crate::physics::collision::traverse_blocks;
use crate::position::BlockPos;
use crate::world::block::model::Direction;
use crate::world::block::{BlockStateData, BlockStateTable, FluidKind};
use crate::world::chunk::ChunkStore;

const FLINT_AND_STEEL_USE: &str = "item.flintandsteel.use";
const FIRE_EXTINGUISH: &str = "block.fire.extinguish";
const BUCKET_EMPTY: &str = "item.bucket.empty";
const BUCKET_EMPTY_LAVA: &str = "item.bucket.empty_lava";
const BUCKET_EMPTY_FISH: &str = "item.bucket.empty_fish";
const BUCKET_EMPTY_AXOLOTL: &str = "item.bucket.empty_axolotl";
const BUCKET_EMPTY_TADPOLE: &str = "item.bucket.empty_tadpole";
const BUCKET_EMPTY_SULFUR_CUBE: &str = "item.bucket.empty_sulfur_cube";
const BUCKET_FILL: &str = "item.bucket.fill";
const BUCKET_FILL_LAVA: &str = "item.bucket.fill_lava";
const BUCKET_FILL_POWDER_SNOW: &str = "item.bucket.fill_powder_snow";
pub(super) const BUCKET_EMPTY_POWDER_SNOW: &str = "item.bucket.empty_powder_snow";

const DIRECTIONS: [Direction; 6] = [
    Direction::Down,
    Direction::Up,
    Direction::North,
    Direction::South,
    Direction::West,
    Direction::East,
];

/// The block states a bucket click reads.
#[derive(Clone, Copy)]
pub(super) struct BucketWorld<'a> {
    pub table: BlockStateTable,
    pub chunks: &'a ChunkStore,
    pub sneaking: bool,
    pub creative: bool,
    pub water_evaporates: bool,
}

fn state_at(table: BlockStateTable, chunks: &ChunkStore, pos: BlockPos) -> &'static BlockStateData {
    table.block_state_data(chunks.get_block_state(pos.x, pos.y, pos.z))
}

fn property_is(data: &BlockStateData, key: &str, value: &str) -> bool {
    data.properties().get(key) == Some(value)
}

const FLAMMABLE: [&str; 190] = [
    "oak_planks",
    "spruce_planks",
    "birch_planks",
    "jungle_planks",
    "acacia_planks",
    "cherry_planks",
    "dark_oak_planks",
    "pale_oak_planks",
    "poplar_planks",
    "mangrove_planks",
    "bamboo_planks",
    "bamboo_mosaic",
    "oak_slab",
    "spruce_slab",
    "birch_slab",
    "jungle_slab",
    "acacia_slab",
    "cherry_slab",
    "dark_oak_slab",
    "pale_oak_slab",
    "poplar_slab",
    "mangrove_slab",
    "bamboo_slab",
    "bamboo_mosaic_slab",
    "oak_fence_gate",
    "spruce_fence_gate",
    "birch_fence_gate",
    "jungle_fence_gate",
    "acacia_fence_gate",
    "cherry_fence_gate",
    "dark_oak_fence_gate",
    "pale_oak_fence_gate",
    "poplar_fence_gate",
    "mangrove_fence_gate",
    "bamboo_fence_gate",
    "oak_fence",
    "spruce_fence",
    "birch_fence",
    "jungle_fence",
    "acacia_fence",
    "cherry_fence",
    "dark_oak_fence",
    "pale_oak_fence",
    "poplar_fence",
    "mangrove_fence",
    "bamboo_fence",
    "oak_stairs",
    "birch_stairs",
    "spruce_stairs",
    "jungle_stairs",
    "acacia_stairs",
    "cherry_stairs",
    "dark_oak_stairs",
    "pale_oak_stairs",
    "poplar_stairs",
    "mangrove_stairs",
    "bamboo_stairs",
    "bamboo_mosaic_stairs",
    "oak_log",
    "spruce_log",
    "birch_log",
    "jungle_log",
    "acacia_log",
    "cherry_log",
    "pale_oak_log",
    "poplar_log",
    "dark_oak_log",
    "mangrove_log",
    "bamboo_block",
    "stripped_oak_log",
    "stripped_spruce_log",
    "stripped_birch_log",
    "stripped_jungle_log",
    "stripped_acacia_log",
    "stripped_cherry_log",
    "stripped_dark_oak_log",
    "stripped_pale_oak_log",
    "stripped_poplar_log",
    "stripped_mangrove_log",
    "stripped_bamboo_block",
    "stripped_oak_wood",
    "stripped_spruce_wood",
    "stripped_birch_wood",
    "stripped_jungle_wood",
    "stripped_acacia_wood",
    "stripped_cherry_wood",
    "stripped_dark_oak_wood",
    "stripped_pale_oak_wood",
    "stripped_poplar_wood",
    "stripped_mangrove_wood",
    "oak_wood",
    "spruce_wood",
    "birch_wood",
    "jungle_wood",
    "acacia_wood",
    "cherry_wood",
    "pale_oak_wood",
    "poplar_wood",
    "dark_oak_wood",
    "mangrove_wood",
    "mangrove_roots",
    "oak_leaves",
    "spruce_leaves",
    "birch_leaves",
    "jungle_leaves",
    "acacia_leaves",
    "cherry_leaves",
    "dark_oak_leaves",
    "pale_oak_leaves",
    "mangrove_leaves",
    "red_poplar_leaves",
    "orange_poplar_leaves",
    "yellow_poplar_leaves",
    "bookshelf",
    "tnt",
    "short_grass",
    "fern",
    "dead_bush",
    "short_dry_grass",
    "tall_dry_grass",
    "sunflower",
    "lilac",
    "rose_bush",
    "peony",
    "red_shrub",
    "tall_grass",
    "large_fern",
    "dandelion",
    "golden_dandelion",
    "poppy",
    "open_eyeblossom",
    "closed_eyeblossom",
    "blue_orchid",
    "allium",
    "azure_bluet",
    "red_tulip",
    "orange_tulip",
    "white_tulip",
    "pink_tulip",
    "oxeye_daisy",
    "cornflower",
    "lily_of_the_valley",
    "torchflower",
    "pitcher_plant",
    "wither_rose",
    "pink_petals",
    "wildflowers",
    "leaf_litter",
    "cactus_flower",
    "vine",
    "coal_block",
    "hay_block",
    "target",
    "pale_moss_block",
    "pale_moss_carpet",
    "pale_hanging_moss",
    "dried_kelp_block",
    "bamboo",
    "scaffolding",
    "lectern",
    "composter",
    "sweet_berry_bush",
    "beehive",
    "bee_nest",
    "azalea_leaves",
    "flowering_azalea_leaves",
    "cave_vines",
    "cave_vines_plant",
    "spore_blossom",
    "azalea",
    "flowering_azalea",
    "big_dripleaf",
    "big_dripleaf_stem",
    "small_dripleaf",
    "hanging_roots",
    "glow_lichen",
    "firefly_bush",
    "bush",
    "acacia_shelf",
    "bamboo_shelf",
    "birch_shelf",
    "cherry_shelf",
    "dark_oak_shelf",
    "jungle_shelf",
    "mangrove_shelf",
    "poplar_shelf",
    "oak_shelf",
    "pale_oak_shelf",
    "spruce_shelf",
    "straw_bed",
];

const DYES: [&str; 16] = [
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

/// Vanilla `FireBlock.canBurn`: a block with ignite odds, unless waterlogged.
fn can_burn(data: &BlockStateData) -> bool {
    let id = data.id();
    let flammable = FLAMMABLE.contains(&id)
        || DYES.iter().any(|dye| {
            id.strip_prefix(dye).is_some_and(|rest| {
                matches!(rest, "_wool" | "_wool_stairs" | "_wool_slab" | "_carpet")
            })
        });
    flammable && !property_is(data, "waterlogged", "true")
}

/// Vanilla `CampfireBlock.canLight`, `CandleBlock.canLight` and
/// `CandleCakeBlock.canLight`.
fn can_light(data: &BlockStateData) -> bool {
    let id = data.id();
    let unlit = property_is(data, "lit", "false");
    let dry = property_is(data, "waterlogged", "false");
    match id {
        "campfire" | "soul_campfire" => unlit && dry,
        "candle_cake" => unlit,
        _ if id.ends_with("_candle_cake") => unlit,
        _ => (id == "candle" || id.ends_with("_candle")) && unlit && dry,
    }
}

/// Vanilla `BaseFireBlock.canBePlacedAt`.
// TODO: a spot that cannot hold fire still takes it when it is the empty
// inside of an obsidian frame (`isPortal`, `PortalShape.findEmptyPortalShape`).
fn can_place_fire(table: BlockStateTable, chunks: &ChunkStore, pos: BlockPos) -> bool {
    if !state_at(table, chunks, pos).is_air() {
        return false;
    }
    let below = state_at(table, chunks, pos.relative(Direction::Down));
    matches!(below.id(), "soul_sand" | "soul_soil")
        || below.is_full_face_sturdy(Direction::Up) == Some(true)
        || DIRECTIONS
            .iter()
            .any(|&direction| can_burn(state_at(table, chunks, pos.relative(direction))))
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub(super) enum FireItem {
    FlintAndSteel,
    FireCharge,
}

impl FireItem {
    pub(super) fn of(kind: ItemKind) -> Option<Self> {
        match kind {
            ItemKind::FlintAndSteel => Some(Self::FlintAndSteel),
            ItemKind::FireCharge => Some(Self::FireCharge),
            _ => None,
        }
    }
}

/// Where `FlintAndSteelItem.useOn` and `FireChargeItem.useOn` light or set
/// fire, or `None` when they fail.
fn fire_use_target(
    table: BlockStateTable,
    chunks: &ChunkStore,
    hit: BlockHitResult,
) -> Option<BlockPos> {
    if can_light(state_at(table, chunks, hit.block_pos)) {
        return Some(hit.block_pos);
    }
    let pos = hit.block_pos.relative(hit.face);
    can_place_fire(table, chunks, pos).then_some(pos)
}

/// Vanilla `FlintAndSteelItem.useOn` and `FireChargeItem.useOn`; whether the
/// use succeeded. Flint and steel plays its sound for everyone but the user;
/// a fire charge's goes to everyone, the user included, so the server's is
/// the only one.
// TODO: the used stack is not damaged or shrunk until the server's update.
pub(super) fn use_fire_item(
    item: FireItem,
    table: BlockStateTable,
    chunks: &ChunkStore,
    audio: &AudioEngine,
    hit: BlockHitResult,
) -> bool {
    let Some(pos) = fire_use_target(table, chunks, hit) else {
        return false;
    };
    if item == FireItem::FlintAndSteel {
        play_block_sound(
            audio,
            FLINT_AND_STEEL_USE,
            pos,
            1.0,
            fastrand::f32() * 0.4 + 0.8,
        );
    }
    true
}

/// A filled `BucketItem`: the fluid it holds and its empty sound.
#[derive(Clone, Copy, PartialEq, Debug)]
struct FilledBucket {
    fluid: FluidKind,
    sound: &'static str,
    category: u8,
}

impl FilledBucket {
    fn of(kind: ItemKind) -> Option<Self> {
        let (fluid, sound, category) = match kind {
            ItemKind::WaterBucket => (FluidKind::Water, BUCKET_EMPTY, CATEGORY_BLOCKS),
            ItemKind::LavaBucket => (FluidKind::Lava, BUCKET_EMPTY_LAVA, CATEGORY_BLOCKS),
            ItemKind::CodBucket
            | ItemKind::SalmonBucket
            | ItemKind::PufferfishBucket
            | ItemKind::TropicalFishBucket => {
                (FluidKind::Water, BUCKET_EMPTY_FISH, CATEGORY_NEUTRAL)
            }
            ItemKind::AxolotlBucket => (FluidKind::Water, BUCKET_EMPTY_AXOLOTL, CATEGORY_NEUTRAL),
            ItemKind::TadpoleBucket => (FluidKind::Water, BUCKET_EMPTY_TADPOLE, CATEGORY_NEUTRAL),
            ItemKind::SulfurCubeBucket => {
                (FluidKind::Empty, BUCKET_EMPTY_SULFUR_CUBE, CATEGORY_NEUTRAL)
            }
            _ => return None,
        };
        Some(Self {
            fluid,
            sound,
            category,
        })
    }
}

/// Vanilla `LiquidBlockContainer`: a waterloggable block, or one of the
/// plants that hold water without a property.
fn is_liquid_container(data: &BlockStateData) -> bool {
    data.properties().get("waterlogged").is_some()
        || matches!(
            data.id(),
            "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass"
        )
}

/// `LiquidBlockContainer.canPlaceLiquid` and its overrides.
fn can_place_liquid(data: &BlockStateData, fluid: FluidKind, creative: bool) -> bool {
    if fluid != FluidKind::Water {
        return false;
    }
    match data.id() {
        "kelp" | "kelp_plant" | "seagrass" | "tall_seagrass" => false,
        "barrier" => creative,
        _ if data.id().ends_with("_slab") => !property_is(data, "type", "double"),
        _ => is_liquid_container(data),
    }
}

/// `BlockState.canBeReplaced(Fluid)`.
fn can_be_replaced_by_fluid(data: &BlockStateData) -> bool {
    !matches!(data.id(), "end_gateway" | "end_portal")
        && (data.is_replaceable() || !data.legacy_solid())
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Emptied {
    Evaporated(BlockPos),
    Poured(BlockPos),
}

/// Vanilla `BucketItem.emptyContents`: where the bucket emptied, if it did.
/// `hit` is `None` on the retry past the clicked block.
fn empty_contents(
    world: BucketWorld,
    bucket: FilledBucket,
    pos: BlockPos,
    hit: Option<BlockHitResult>,
) -> Option<Emptied> {
    if bucket.fluid == FluidKind::Empty {
        return Some(Emptied::Poured(pos));
    }
    let data = state_at(world.table, world.chunks, pos);
    let place_liquid =
        can_be_replaced_by_fluid(data) || can_place_liquid(data, bucket.fluid, world.creative);
    let can_place_inside = data.is_air() || place_liquid && (!world.sneaking || hit.is_none());
    if !can_place_inside {
        let hit = hit?;
        let next = hit.block_pos.relative(hit.face);
        return empty_contents(world, bucket, next, None);
    }
    if world.water_evaporates && bucket.fluid == FluidKind::Water {
        return Some(Emptied::Evaporated(pos));
    }
    Some(Emptied::Poured(pos))
}

/// `BucketItem.use` of a filled bucket on the block under the crosshair.
fn use_filled(world: BucketWorld, bucket: FilledBucket, hit: BlockHitResult) -> Option<Emptied> {
    let clicked = state_at(world.table, world.chunks, hit.block_pos);
    let place_pos = if is_liquid_container(clicked) && bucket.fluid == FluidKind::Water {
        hit.block_pos
    } else {
        hit.block_pos.relative(hit.face)
    };
    empty_contents(world, bucket, place_pos, Some(hit))
}

/// `BucketPickup.getPickupSound` of a block an empty bucket takes up.
fn pickup_sound(data: &BlockStateData) -> Option<&'static str> {
    match data.id() {
        "water" => property_is(data, "level", "0").then_some(BUCKET_FILL),
        "lava" => property_is(data, "level", "0").then_some(BUCKET_FILL_LAVA),
        "powder_snow" => Some(BUCKET_FILL_POWDER_SNOW),
        "bubble_column" => Some(BUCKET_FILL),
        _ => property_is(data, "waterlogged", "true").then_some(BUCKET_FILL),
    }
}

/// The box of a source fluid's `FluidState.getShape`, none for any other
/// fluid, which `ClipContext.Fluid.SOURCE_ONLY` ignores.
fn source_fluid_box(
    table: BlockStateTable,
    chunks: &ChunkStore,
    pos: BlockPos,
    data: &BlockStateData,
) -> Option<LocalBox> {
    let fluid = data.fluid();
    if fluid.kind == FluidKind::Empty || fluid.amount != 8 || fluid.falling {
        return None;
    }
    let above = state_at(table, chunks, pos.relative(Direction::Up)).fluid();
    let height = if above.kind == fluid.kind {
        1.0
    } else {
        f64::from(fluid.height())
    };
    Some([0.0, 0.0, 0.0, 1.0, height, 1.0])
}

/// The block `getPlayerPOVHitResult(SOURCE_ONLY)` reaches: the first whose
/// outline or source fluid the ray enters.
fn source_ray(
    table: BlockStateTable,
    chunks: &ChunkStore,
    from: DVec3,
    to: DVec3,
) -> Option<BlockPos> {
    traverse_blocks(from, to, |pos| {
        let data = state_at(table, chunks, pos);
        let block_hit = !data.is_air()
            && clip_shape(
                from,
                to,
                data.outline_shape_position(pos.x, pos.y, pos.z),
                outline_shape_holding_data(data, None),
            )
            .is_some();
        let fluid_hit = source_fluid_box(table, chunks, pos, data).is_some_and(|fluid| {
            let offset = DVec3::new(f64::from(pos.x), f64::from(pos.y), f64::from(pos.z));
            clip_shape(from, to, offset, &[fluid]).is_some()
        });
        (block_hit || fluid_hit).then_some(pos)
    })
}

/// The ray of `Item.getPlayerPOVHitResult`.
#[derive(Clone, Copy)]
pub(super) struct BucketRay {
    pub eye: DVec3,
    pub direction: DVec3,
    pub reach: f64,
    pub player_pos: DVec3,
}

/// Vanilla `BucketItem.use`, `None` when it passes. Plays the sounds the
/// server leaves the user out of: a filled bucket's empty sound and an empty
/// bucket's pickup sound. Returns whether the use succeeded.
// TODO: adventure mode's `mayUseItemAt`, and the world border's
// `mayInteract`, are not checked.
pub(super) fn use_bucket(
    kind: ItemKind,
    world: BucketWorld,
    ray: BucketRay,
    audio: &AudioEngine,
) -> Option<bool> {
    let to = ray.eye + ray.direction * ray.reach;
    if kind == ItemKind::Bucket {
        let pos = source_ray(world.table, world.chunks, ray.eye, to)?;
        let Some(sound) = pickup_sound(state_at(world.table, world.chunks, pos)) else {
            return Some(false);
        };
        play_sound(
            audio,
            sound,
            CATEGORY_PLAYERS,
            Position::new(ray.player_pos.x, ray.player_pos.y, ray.player_pos.z),
            1.0,
            1.0,
        );
        return Some(true);
    }
    let bucket = FilledBucket::of(kind)?;
    let hit = super::interaction::raycast(
        ray.eye,
        ray.direction.as_vec3(),
        ray.reach as f32,
        world.chunks,
        world.table,
        None,
    )?;
    let emptied = use_filled(world, bucket, hit);
    match emptied {
        Some(Emptied::Evaporated(pos)) => play_sound(
            audio,
            FIRE_EXTINGUISH,
            CATEGORY_BLOCKS,
            block_center(pos),
            0.5,
            2.6 + (fastrand::f32() - fastrand::f32()) * 0.8,
        ),
        Some(Emptied::Poured(pos)) => play_sound(
            audio,
            bucket.sound,
            bucket.category,
            block_center(pos),
            1.0,
            1.0,
        ),
        None => {}
    }
    Some(emptied.is_some())
}

fn block_center(pos: BlockPos) -> Position {
    Position::new(
        f64::from(pos.x) + 0.5,
        f64::from(pos.y) + 0.5,
        f64::from(pos.z) + 0.5,
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::block_registry::BlockRegistry;

    fn table() -> BlockStateTable {
        BlockRegistry::native().block_state_table()
    }

    fn put(chunks: &ChunkStore, pos: (i32, i32, i32), name: &str, props: &[(&str, &str)]) {
        let table = table();
        let mut state = table.first_state_of(name).expect("state");
        for (key, value) in props {
            state = table.with_property(state, key, value).expect("property");
        }
        chunks.set_block_state(pos.0, pos.1, pos.2, state, table);
    }

    fn hit_top(x: i32, y: i32, z: i32) -> BlockHitResult {
        BlockHitResult {
            block_pos: BlockPos::new(x, y, z),
            face: Direction::Up,
            hit_point: DVec3::new(f64::from(x) + 0.5, f64::from(y) + 1.0, f64::from(z) + 0.5),
        }
    }

    fn world(chunks: &ChunkStore) -> BucketWorld<'_> {
        BucketWorld {
            table: table(),
            chunks,
            sneaking: false,
            creative: false,
            water_evaporates: false,
        }
    }

    fn water_bucket() -> FilledBucket {
        FilledBucket::of(ItemKind::WaterBucket).expect("water bucket")
    }

    #[test]
    fn fire_goes_on_the_face_when_it_has_support() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "stone", &[]);
        assert_eq!(
            fire_use_target(table(), &chunks, hit_top(1, 63, 1)),
            Some(BlockPos::new(1, 64, 1))
        );
    }

    #[test]
    fn fire_needs_support_or_something_to_burn() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 64, 1), "stone_slab", &[("type", "bottom")]);
        assert_eq!(fire_use_target(table(), &chunks, hit_top(1, 64, 1)), None);
        put(&chunks, (2, 65, 1), "oak_planks", &[]);
        assert_eq!(
            fire_use_target(table(), &chunks, hit_top(1, 64, 1)),
            Some(BlockPos::new(1, 65, 1))
        );
    }

    #[test]
    fn fire_goes_on_soul_sand_and_not_into_a_filled_space() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "soul_sand", &[]);
        assert!(can_place_fire(table(), &chunks, BlockPos::new(1, 64, 1)));
        put(&chunks, (1, 64, 1), "stone", &[]);
        assert!(!can_place_fire(table(), &chunks, BlockPos::new(1, 64, 1)));
    }

    #[test]
    fn lit_or_wet_light_sources_cannot_be_lit() {
        let chunks = ChunkStore::with_origin_chunk();
        let lights = |name: &str, props: &[(&str, &str)]| {
            put(&chunks, (1, 64, 1), name, props);
            can_light(state_at(table(), &chunks, BlockPos::new(1, 64, 1)))
        };
        assert!(lights(
            "campfire",
            &[("lit", "false"), ("waterlogged", "false")]
        ));
        assert!(!lights("campfire", &[("lit", "true")]));
        assert!(!lights(
            "soul_campfire",
            &[("lit", "false"), ("waterlogged", "true")]
        ));
        assert!(lights(
            "red_candle",
            &[("lit", "false"), ("waterlogged", "false")]
        ));
        assert!(!lights("candle", &[("lit", "true")]));
        assert!(lights("candle_cake", &[("lit", "false")]));
        assert!(lights("blue_candle_cake", &[("lit", "false")]));
        assert!(!lights("blue_candle_cake", &[("lit", "true")]));
        assert!(!lights("stone", &[]));
    }

    #[test]
    fn flammable_blocks_include_the_dyed_ones() {
        let chunks = ChunkStore::with_origin_chunk();
        let burns = |name: &str| {
            put(&chunks, (1, 64, 1), name, &[]);
            can_burn(state_at(table(), &chunks, BlockPos::new(1, 64, 1)))
        };
        assert!(burns("oak_planks"));
        assert!(burns("light_blue_wool"));
        assert!(burns("red_carpet"));
        assert!(!burns("moss_carpet"));
        assert!(!burns("stone"));
    }

    #[test]
    fn a_bucket_pours_against_the_clicked_face() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "stone", &[]);
        assert_eq!(
            use_filled(world(&chunks), water_bucket(), hit_top(1, 63, 1)),
            Some(Emptied::Poured(BlockPos::new(1, 64, 1)))
        );
    }

    #[test]
    fn a_bucket_pours_into_a_waterloggable_block_it_clicked() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "oak_stairs", &[]);
        assert_eq!(
            use_filled(world(&chunks), water_bucket(), hit_top(1, 63, 1)),
            Some(Emptied::Poured(BlockPos::new(1, 63, 1)))
        );
        let lava = FilledBucket::of(ItemKind::LavaBucket).expect("lava bucket");
        assert_eq!(
            use_filled(world(&chunks), lava, hit_top(1, 63, 1)),
            Some(Emptied::Poured(BlockPos::new(1, 64, 1)))
        );
    }

    #[test]
    fn a_bucket_retries_past_a_block_it_cannot_fill() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "stone", &[]);
        put(&chunks, (1, 64, 1), "stone", &[]);
        assert_eq!(
            use_filled(world(&chunks), water_bucket(), hit_top(1, 63, 1)),
            None
        );
    }

    #[test]
    fn water_evaporates_in_the_nether_but_lava_does_not() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 63, 1), "stone", &[]);
        let nether = BucketWorld {
            water_evaporates: true,
            ..world(&chunks)
        };
        assert_eq!(
            use_filled(nether, water_bucket(), hit_top(1, 63, 1)),
            Some(Emptied::Evaporated(BlockPos::new(1, 64, 1)))
        );
        let lava = FilledBucket::of(ItemKind::LavaBucket).expect("lava bucket");
        assert_eq!(
            use_filled(nether, lava, hit_top(1, 63, 1)),
            Some(Emptied::Poured(BlockPos::new(1, 64, 1)))
        );
    }

    #[test]
    fn mob_buckets_are_neutral_with_their_own_sound() {
        let axolotl = FilledBucket::of(ItemKind::AxolotlBucket).expect("axolotl bucket");
        assert_eq!(axolotl.sound, BUCKET_EMPTY_AXOLOTL);
        assert_eq!(axolotl.category, CATEGORY_NEUTRAL);
        assert_eq!(water_bucket().category, CATEGORY_BLOCKS);
        assert!(FilledBucket::of(ItemKind::Bucket).is_none());
    }

    #[test]
    fn an_empty_bucket_picks_up_sources_and_waterlogged_blocks() {
        let chunks = ChunkStore::with_origin_chunk();
        let sound = |name: &str, props: &[(&str, &str)]| {
            put(&chunks, (1, 64, 1), name, props);
            pickup_sound(state_at(table(), &chunks, BlockPos::new(1, 64, 1)))
        };
        assert_eq!(sound("water", &[("level", "0")]), Some(BUCKET_FILL));
        assert_eq!(sound("water", &[("level", "3")]), None);
        assert_eq!(sound("lava", &[("level", "0")]), Some(BUCKET_FILL_LAVA));
        assert_eq!(sound("powder_snow", &[]), Some(BUCKET_FILL_POWDER_SNOW));
        assert_eq!(
            sound("oak_stairs", &[("waterlogged", "true")]),
            Some(BUCKET_FILL)
        );
        assert_eq!(sound("oak_stairs", &[("waterlogged", "false")]), None);
        assert_eq!(sound("stone", &[]), None);
    }

    #[test]
    fn the_source_ray_stops_at_source_fluid_only() {
        let chunks = ChunkStore::with_origin_chunk();
        put(&chunks, (1, 64, 1), "water", &[("level", "3")]);
        put(&chunks, (1, 63, 1), "water", &[("level", "0")]);
        let from = DVec3::new(1.5, 66.5, 1.5);
        let to = DVec3::new(1.5, 62.5, 1.5);
        assert_eq!(
            source_ray(table(), &chunks, from, to),
            Some(BlockPos::new(1, 63, 1))
        );
    }
}
