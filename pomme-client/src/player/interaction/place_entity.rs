//! The client's own answer to placing an entity from an item: item frames
//! (`HangingEntityItem.useOn`), minecarts (`MinecartItem.useOn`), boats
//! (`BoatItem.use`), spawn eggs on a fluid (`SpawnEggItem.use`) and end
//! crystals (`EndCrystalItem.useOn`). A success swings the hand and a
//! failure ends the click; `CONSUME` is a success without the swing.
// TODO: paintings, which pick their variant in `Painting.create`;
// `mayUseItemAt` (adventure mode's `can_place_on`); the `fixed` flag of a
// frame's entity data.

use glam::DVec3;
use pomme_item::ItemStackData;
use pomme_registry::builtin::EntityKind;
use pomme_registry::tags;

use super::{
    BlockHitResult, ChunkStore, InteractionState, UseResult, clip_shape, item_resource_name,
};
use crate::entity::dimensions::EntityDimensions;
use crate::entity::minecart::{adjusted_to_rails, rail_shape_at};
use crate::entity::{EntityStore, LivingEntity, boat_collider, living_entity_aabb};
use crate::physics::aabb::Aabb;
use crate::physics::block_shape::{self, CollisionContext, LocalBox};
use crate::physics::collision::{self, CollisionWorld};
use crate::position::BlockPos;
use crate::world::block::model::Direction;
use crate::world::block::{BlockStateData, BlockStateTable, BlockTags, FluidKind};

/// Vanilla `ItemFrame.createBoundingBox` without a framed map.
const FRAME_SIZE: f64 = 0.75;
const FRAME_DEPTH: f64 = 0.0625;
const FRAME_SHIFT: f64 = 0.46875;
/// The offset a fluid's top gives the box a `ClipContext.Fluid` ray reads.
const FULL_HEIGHT: f64 = 1.0;
const PROJECTILE_PICK_RADIUS: f64 = 1.0;

/// What the placements read of the world around the player.
#[derive(Clone, Copy)]
pub(super) struct PlaceWorld<'a> {
    pub chunks: &'a ChunkStore,
    pub table: BlockStateTable,
    pub block_tags: &'a BlockTags,
    pub entities: &'a EntityStore,
    pub non_living: &'a crate::entity::non_living::NonLivingStore,
    pub items: &'a crate::entity::ItemEntityStore,
    pub is_spectator: &'a dyn Fn(&LivingEntity) -> bool,
    pub spectator: bool,
    pub player_aabb: Aabb,
}

/// Which fluids a `ClipContext` ray stops at.
#[derive(Clone, Copy, PartialEq)]
enum Fluids {
    SourceOnly,
    Any,
}

pub(super) fn is_item_frame_item(item: &str) -> bool {
    matches!(item, "item_frame" | "glow_item_frame")
}

pub(super) fn is_minecart_item(item: &str) -> bool {
    item.ends_with("minecart")
}

pub(super) fn is_boat_item(item: &str) -> bool {
    item.ends_with("_boat") || item.ends_with("_raft")
}

pub(super) fn is_spawn_egg_item(item: &str) -> bool {
    item.ends_with("_spawn_egg")
}

impl PlaceWorld<'_> {
    /// Vanilla `Level.noBlockCollision` and `noBorderCollision`, negated.
    fn blocked(&self, border: &crate::world::border::WorldBorder, aabb: &Aabb) -> bool {
        let ctx = CollisionContext::entity(aabb.min.y, false, false);
        let walls = border
            .collision_boxes(aabb.center(), aabb)
            .is_some_and(|walls| walls.iter().any(|wall| wall.intersects(aabb)));
        walls || !collision::no_collision(CollisionWorld::new(self.chunks, self.table), aabb, &ctx)
    }

    fn block_data(&self, pos: BlockPos) -> &'static BlockStateData {
        self.table
            .block_state_data(self.chunks.get_block_state(pos.x, pos.y, pos.z))
    }

    pub(super) fn block_id(&self, pos: BlockPos) -> &'static str {
        self.block_data(pos).id()
    }
}

impl InteractionState {
    /// `HangingEntityItem.useOn` for an item frame, whose
    /// `ItemFrameItem.mayPlace` takes any face inside the build height, and
    /// `ItemFrame.survives`.
    pub(super) fn item_frame_use_on(&self, world: &PlaceWorld, hit: BlockHitResult) -> UseResult {
        let pos = hit.block_pos.relative(hit.face);
        let min_y = world.chunks.min_y();
        if pos.y < min_y || pos.y >= min_y + world.chunks.height() as i32 {
            return UseResult::Fail;
        }
        let pop_box = frame_box(pos, hit.face);
        let wall = world.block_data(hit.block_pos);
        let supported = wall.legacy_solid()
            || hit.face.is_horizontal() && matches!(wall.id(), "repeater" | "comparator");
        let crowded = world.non_living.entities().any(|(_, other)| {
            other.is_hanging()
                && other.direction == hit.face
                && other
                    .bounding_box()
                    .is_some_and(|other| other.intersects(&pop_box))
        });
        let survives = !world.blocked(&self.world_border, &pop_box) && supported && !crowded;
        UseResult::Success { swing: survives }
    }

    /// `EndCrystalItem.useOn`: obsidian and bedrock take a crystal if nothing
    /// is in the two blocks above. Otherwise the click fails, and isn't passed
    /// on to the item's use and the other hand.
    pub(super) fn end_crystal_use_on(&self, world: &PlaceWorld, hit: BlockHitResult) -> UseResult {
        let base = world.block_id(hit.block_pos);
        let above = hit.block_pos.relative(Direction::Up);
        if !matches!(base, "obsidian" | "bedrock") || !world.block_data(above).is_air() {
            return UseResult::Fail;
        }
        let cell = Aabb::block(above.x, above.y, above.z);
        let space = Aabb::new(cell.min, cell.max + DVec3::Y);
        let living = (world.entities.living.values())
            .filter(|entity| !(world.is_spectator)(entity))
            .map(living_entity_aabb);
        let crowded = living
            .chain(world.items.boxes())
            .chain(world.entities.dragon_parts().map(|(_, _, bounds)| bounds))
            .chain(world.non_living.entities().map(|(_, entity)| {
                entity
                    .bounding_box()
                    .unwrap_or_else(|| entity.dimensions_box(*entity.position))
            }))
            .chain((!world.spectator).then_some(world.player_aabb))
            .any(|other| other.intersects(&space));
        if crowded {
            UseResult::Fail
        } else {
            UseResult::Success { swing: true }
        }
    }

    /// `MinecartItem.useOn`: a rail takes the cart, unless under
    /// `minecart_improvements` another cart is in the way.
    pub(super) fn minecart_use_on(&self, world: &PlaceWorld, hit: BlockHitResult) -> UseResult {
        let pos = hit.block_pos;
        if !world
            .block_tags
            .contains("minecraft:rails", world.block_id(pos))
        {
            return UseResult::Fail;
        }
        if world.non_living.experimental_minecarts() {
            let shape = rail_shape_at(world.chunks, world.table, [pos.x, pos.y, pos.z]);
            let spawn = adjusted_to_rails(pos, shape);
            let cart = EntityDimensions::of(EntityKind::Minecart).make_bounding_box(spawn);
            if world
                .non_living
                .minecart_boxes()
                .any(|other| other.intersects(&cart))
            {
                return UseResult::Fail;
            }
        }
        UseResult::Success { swing: true }
    }

    /// `BoatItem.use`.
    // TODO: happy ghasts (whose still timeout isn't synced) block the boat
    // too.
    pub(super) fn boat_use(
        &self,
        world: &PlaceWorld,
        stack: &ItemStackData,
        eye: DVec3,
        look: DVec3,
    ) -> UseResult {
        debug_assert!(is_boat_item(&item_resource_name(stack.kind)));
        let Some(location) = self.fluid_clip(world, eye, look, Fluids::Any) else {
            return UseResult::Pass;
        };
        if pickable_boxes(world).any(|aabb| aabb.contains(eye)) {
            return UseResult::Pass;
        }
        let boat_box = EntityDimensions::of(EntityKind::OakBoat).make_bounding_box(location);
        if world.blocked(&self.world_border, &boat_box)
            || boat_colliders(world).any(|other| other.intersects(&boat_box))
        {
            return UseResult::Fail;
        }
        UseResult::Success { swing: true }
    }

    /// `SpawnEggItem.use`: a spawn egg aimed at a fluid source.
    pub(super) fn spawn_egg_use(&self, world: &PlaceWorld, eye: DVec3, look: DVec3) -> UseResult {
        match self.fluid_clip(world, eye, look, Fluids::SourceOnly) {
            Some(_) => UseResult::Success { swing: true },
            None => UseResult::Pass,
        }
    }

    /// `Item.getPlayerPOVHitResult`: the ray out to the block interaction
    /// range, stopping at the outline of a block or at a fluid's surface.
    fn fluid_clip(
        &self,
        world: &PlaceWorld,
        eye: DVec3,
        look: DVec3,
        fluids: Fluids,
    ) -> Option<DVec3> {
        let end = eye + look * self.block_range;
        collision::traverse_blocks(eye, end, |pos| {
            let data = world.block_data(pos);
            let block_hit = (!data.is_air())
                .then(|| {
                    let outline = block_shape::outline_shape_holding_data(data, None);
                    let offset = data.outline_shape_position(pos.x, pos.y, pos.z);
                    clip_shape(eye, end, offset, outline).map(|(point, _)| point)
                })
                .flatten();
            let fluid = data.fluid();
            let fluid_hit = (fluid.kind != FluidKind::Empty
                && (fluids == Fluids::Any || fluid.amount == 8 && !fluid.falling))
                .then(|| {
                    let above = world.block_data(pos.relative(Direction::Up));
                    let full = above.fluid().kind == fluid.kind;
                    let height = if full {
                        FULL_HEIGHT
                    } else {
                        f64::from(fluid.height())
                    };
                    let shape: [LocalBox; 1] = [[0.0, 0.0, 0.0, 1.0, height, 1.0]];
                    clip_shape(eye, end, pos.corner(), &shape).map(|(point, _)| point)
                })
                .flatten();
            let distance =
                |point: Option<DVec3>| point.map_or(f64::MAX, |p| p.distance_squared(eye));
            if block_hit.is_none() && fluid_hit.is_none() {
                return None;
            }
            if distance(block_hit) <= distance(fluid_hit) {
                block_hit
            } else {
                fluid_hit
            }
        })
    }
}

/// `ItemFrame.createBoundingBox` for an unframed map.
fn frame_box(pos: BlockPos, face: Direction) -> Aabb {
    let center = pos.center() - face.step() * FRAME_SHIFT;
    let step = face.step().abs();
    let size = |along: f64| if along > 0.0 { FRAME_DEPTH } else { FRAME_SIZE };
    let size = DVec3::new(size(step.x), size(step.y), size(step.z));
    Aabb::new(center - size / 2.0, center + size / 2.0)
}

/// `EntitySelector.CAN_BE_PICKED`: the boxes of what a click can land on.
fn pickable_boxes<'a>(world: &'a PlaceWorld) -> impl Iterator<Item = Aabb> + 'a {
    let living = world
        .entities
        .living
        .values()
        .filter(|entity| entity.is_pickable() && !(world.is_spectator)(entity))
        .map(living_entity_aabb);
    let non_living = world
        .non_living
        .entities()
        .filter(|(_, entity)| entity.is_pickable())
        .filter_map(|(_, entity)| {
            // `Projectile.getPickRadius`.
            let radius = if tags::entities::REDIRECTABLE_PROJECTILE.contains(&entity.kind) {
                PROJECTILE_PICK_RADIUS
            } else {
                0.0
            };
            Some(entity.pick_box()?.inflate(DVec3::splat(radius)))
        });
    living.chain(non_living)
}

/// What a new boat collides with (`AbstractBoat.canVehicleCollide`): other
/// boats, shulkers (`canBeCollidedWith`), pushable mobs, minecarts and the
/// player.
fn boat_colliders<'a>(world: &'a PlaceWorld) -> impl Iterator<Item = Aabb> + 'a {
    let entities = world
        .entities
        .living
        .values()
        .filter_map(|entity| boat_collider(entity, (world.is_spectator)(entity)));
    let player = (!world.spectator).then_some(world.player_aabb);
    entities
        .chain(world.non_living.minecart_boxes())
        .chain(player)
}
