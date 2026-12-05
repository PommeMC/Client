//! The client's own answer to placing an entity from an item: item frames
//! (`HangingEntityItem.useOn`), minecarts (`MinecartItem.useOn`), boats
//! (`BoatItem.use`) and spawn eggs on a fluid (`SpawnEggItem.use`). A
//! success swings the hand and a failure ends the click; `CONSUME` is a
//! success without the swing.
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
use crate::entity::{EntityStore, LivingEntity, boat, is_boat, is_pushable, living_entity_aabb};
use crate::physics::aabb::Aabb;
use crate::physics::block_shape::{self, CollisionContext, LocalBox};
use crate::physics::collision::{self, CollisionWorld};
use crate::position::BlockPos;
use crate::world::block::model::Direction;
use crate::world::block::{BlockStateTable, FluidKind};

/// Vanilla `ItemFrame.createBoundingBox` without a framed map.
const FRAME_SIZE: f64 = 0.75;
const FRAME_DEPTH: f64 = 0.0625;
const FRAME_SHIFT: f64 = 0.46875;
/// The offset a fluid's top gives the box a `ClipContext.Fluid` ray reads.
const FULL_HEIGHT: f64 = 1.0;
const PROJECTILE_PICK_RADIUS: f64 = 1.0;
const RAILS: [&str; 4] = ["rail", "powered_rail", "detector_rail", "activator_rail"];

/// What the placements read of the world around the player.
#[derive(Clone, Copy)]
pub(super) struct PlaceWorld<'a> {
    pub chunks: &'a ChunkStore,
    pub table: BlockStateTable,
    pub entities: &'a EntityStore,
    pub non_living: &'a crate::entity::non_living::NonLivingStore,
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
    item.ends_with("_boat") || item.ends_with("_raft") || item.ends_with("_chest_boat")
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

    fn block_id(&self, pos: BlockPos) -> &'static str {
        self.table
            .block_state_data(self.chunks.get_block_state(pos.x, pos.y, pos.z))
            .id()
    }
}

impl InteractionState {
    /// `HangingEntityItem.useOn` for an item frame.
    pub(super) fn item_frame_use_on(&self, world: &PlaceWorld, hit: BlockHitResult) -> UseResult {
        if !hit.face.is_horizontal() {
            return UseResult::Fail;
        }
        let pos = hit.block_pos.relative(hit.face);
        let pop_box = frame_box(pos, hit.face);
        let id = world.block_id(hit.block_pos);
        let supported = world
            .table
            .block_state_data(world.chunks.get_block_state(
                hit.block_pos.x,
                hit.block_pos.y,
                hit.block_pos.z,
            ))
            .legacy_solid()
            || matches!(id, "repeater" | "comparator");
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

    /// `MinecartItem.useOn`.
    // TODO: with `minecart_improvements` on, another minecart in the way fails
    // it; the enabled features aren't kept.
    pub(super) fn minecart_use_on(&self, world: &PlaceWorld, hit: BlockHitResult) -> UseResult {
        if RAILS.contains(&world.block_id(hit.block_pos)) {
            UseResult::Success { swing: true }
        } else {
            UseResult::Fail
        }
    }

    /// `BoatItem.use`.
    // TODO: minecarts (not tracked yet) and happy ghasts (whose still timeout
    // isn't synced) block the boat too.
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
            let state = world.chunks.get_block_state(pos.x, pos.y, pos.z);
            let data = world.table.block_state_data(state);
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
                    let above = world.chunks.get_block_state(pos.x, pos.y + 1, pos.z);
                    let full = world.table.block_state_data(above).fluid().kind == fluid.kind;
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
/// boats, shulkers (`canBeCollidedWith`), pushable mobs and the player.
fn boat_colliders<'a>(world: &'a PlaceWorld) -> impl Iterator<Item = Aabb> + 'a {
    let entities = world.entities.living.values().filter_map(|entity| {
        if is_boat(entity.entity_type) {
            Some(boat::boat_aabb(entity))
        } else if entity.entity_type == EntityKind::Shulker {
            (entity.health > 0.0).then(|| living_entity_aabb(entity))
        } else {
            is_pushable(entity, (world.is_spectator)(entity)).then(|| {
                EntityDimensions::of(entity.entity_type).make_bounding_box(*entity.position)
            })
        }
    });
    let player = (!world.spectator).then_some(world.player_aabb);
    entities.chain(player)
}
