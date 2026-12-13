//! The movement of a mount its rider steers: vanilla
//! `LivingEntity.travelRidden`, which the client of the controlling player
//! simulates and reports with `MoveVehicle`.

use glam::{DVec3, dvec3};
use pomme_item::ItemStack;
use pomme_item::components::EquipmentSlot;
use pomme_registry::builtin::{EntityKind, ItemKind};

use crate::attribute::AttributeKind;
use crate::entity::components::LookDirection;
use crate::entity::{LivingEntity, living_entity_aabb};
use crate::physics::block_shape::CollisionContext;
use crate::physics::collision::{CollisionWorld, no_collision, resolve_collision};
use crate::physics::movement::{
    Bouncer, CLIMB_UP_VELOCITY, FLUID_JUMP_THRESHOLD, GROUND_ACCEL_FACTOR, HORIZONTAL_DRAG,
    VERTICAL_DRAG, block_bounce, check_supporting_block, clamp_climbable_velocity,
    climbable_state_at, collided_axes, contains_any_liquid, entity_block_jump_factor,
    entity_block_speed_factor, modified_friction, movement_delta, on_climbable_at, on_pos_of,
    restitute_after_collisions, vanilla_yaw_sin_cos, water_falling_adjusted_y,
};
use crate::player::{FluidContact, LAVA_CURRENT_SCALE, fluid_contact, water_contact};
use crate::position::{BlockPos, ChunkPos};
use crate::world::block::{BlockTags, FluidKind};

/// `LivingEntity.getFlyingSpeed` for a mount a player controls.
const RIDDEN_FLYING_SPEED_FACTOR: f32 = 0.1;
/// `LivingEntity.getWaterSlowDown`.
const WATER_SLOW_DOWN: f32 = 0.8;
/// `travelInWater`'s slow down while sprinting.
const SPRINTING_WATER_SLOW_DOWN: f32 = 0.9;
/// `travelInWater`'s water walker target.
const WATER_WALKER_SLOW_DOWN: f32 = 0.546_000_06;
const WATER_SPEED: f32 = 0.02;
const WATER_VERTICAL_DRAG: f32 = 0.8;
/// `travelInLava`'s `moveRelative` speed and drags.
const LAVA_SPEED: f32 = 0.02;
const LAVA_SHALLOW_HORIZONTAL_DRAG: f32 = 0.5;
const LAVA_SHALLOW_VERTICAL_DRAG: f32 = 0.8;
const LAVA_DEEP_DRAG: f32 = 0.5;
/// `LivingEntity.floatInLiquidWhileRidden`.
const FLOAT_ACCELERATION: f64 = 0.04;
/// `LivingEntity.jumpOutOfFluid`.
const JUMP_OUT_OF_FLUID_HEIGHT: f32 = 0.6;
const JUMP_OUT_OF_FLUID_SPEED: f32 = 0.3;
/// The rider's pitch a mount looks up by (`AbstractHorse.getRiddenRotation`).
pub(crate) const RIDDEN_PITCH_FACTOR: f32 = 0.5;
/// `AbstractHorse.getRiddenInput`: strafing is halved, backing up quartered.
const RIDDEN_STRAFE_FACTOR: f32 = 0.5;
const RIDDEN_BACKWARD_FACTOR: f32 = 0.25;
/// `PlayerRideableJumping.getPlayerJumpPendingScale`.
const FULL_JUMP_AMOUNT: i32 = 90;
const MIN_JUMP_PENDING_SCALE: f32 = 0.4;

/// What a mount reads of its controlling player (`xxa`, `zza`,
/// `isSprinting` and its rotation) at the start of its tick.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rider {
    pub forward: f32,
    pub strafe: f32,
    pub sprinting: bool,
    pub look: LookDirection,
}

/// A steered mount's state besides what every entity has.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct RiddenState {
    pub rider: Rider,
    /// `LivingEntity.speed`, set from the rider each tick.
    pub speed: f32,
    /// `AbstractHorse.playerJumpPendingScale`.
    pub jump_pending_scale: f32,
    /// The vehicle's `Entity.jumping` (`LivingEntity.jumping`), reset every
    /// tick by `isImmobile`, so it only keeps one tick from executing its
    /// charge twice.
    pub jumping: bool,
    pub supporting_block: Option<BlockPos>,
    on_ground_no_blocks: bool,
    horizontal_collision: bool,
    water_height: f64,
    lava_height: f64,
    /// `Entity.isInPowderSnow` / `wasInPowderSnow`, refreshed from the mount's
    /// box each tick.
    in_powder_snow: bool,
    was_in_powder_snow: bool,
    /// `AbstractHorse.allowStandSliding`, cleared once the mount stops rearing.
    pub allow_stand_sliding: bool,
    /// `Entity.isNoGravity`.
    pub no_gravity: bool,
}

impl RiddenState {
    /// `Entity.isInLava`, from the contact `update_fluids` recorded.
    pub fn is_in_lava(&self) -> bool {
        self.lava_height > 0.0
    }
}

/// An attribute's value, the server's or the type's own base before it
/// has sent one.
pub fn attribute(mob: &LivingEntity, attribute: AttributeKind) -> f64 {
    mob.attributes
        .value(attribute)
        .unwrap_or_else(|| base_attribute(mob, attribute))
}

fn base_attribute(mob: &LivingEntity, attribute: AttributeKind) -> f64 {
    if crate::entity::is_camel(mob.entity_type) {
        // `Camel.createAttributes`.
        match attribute {
            AttributeKind::MovementSpeed => return f64::from(0.09_f32),
            AttributeKind::JumpStrength => return f64::from(0.42_f32),
            AttributeKind::StepHeight => return 1.5,
            _ => {}
        }
    }
    if crate::entity::is_equine(&mob.entity_type) {
        // `AbstractHorse.createBaseHorseAttributes`, overridden per kind. These
        // are the pre-spawn defaults; the server's `UpdateAttributes` replaces
        // them with each horse's randomized values once it arrives.
        let speed = match mob.entity_type {
            // `AbstractChestedHorse.createBaseChestedHorseAttributes`.
            EntityKind::Donkey | EntityKind::Mule => 0.175_f32,
            // `SkeletonHorse.createAttributes`.
            EntityKind::SkeletonHorse => 0.2,
            _ => 0.225,
        };
        let jump = match mob.entity_type {
            EntityKind::Donkey | EntityKind::Mule => 0.5_f32,
            _ => 0.7,
        };
        match attribute {
            AttributeKind::MovementSpeed => return f64::from(speed),
            AttributeKind::JumpStrength => return f64::from(jump),
            AttributeKind::StepHeight => return 1.0,
            _ => {}
        }
    }
    attribute.definition().default_value
}

/// `PlayerRideableJumping.getPlayerJumpPendingScale`.
pub(crate) fn player_jump_pending_scale(amount: i32) -> f32 {
    if amount >= FULL_JUMP_AMOUNT {
        1.0
    } else {
        MIN_JUMP_PENDING_SCALE + 0.4 * amount as f32 / FULL_JUMP_AMOUNT as f32
    }
}

/// `LivingEntity.getJumpPower(float)`: `JUMP_STRENGTH * multiplier * block
/// jump factor`, with no jump boost (Pomme tracks no mount mob effects).
pub(crate) fn get_jump_power(
    mob: &LivingEntity,
    multiplier: f32,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) -> f32 {
    attribute(mob, AttributeKind::JumpStrength) as f32
        * multiplier
        * entity_block_jump_factor(*mob.position, mob.ridden.supporting_block, world, tags)
}

/// `AbstractHorse.getRiddenInput`: strafe halved, backing up quartered.
pub(crate) fn ridden_input(rider: Rider) -> DVec3 {
    let forward = if rider.forward <= 0.0 {
        rider.forward * RIDDEN_BACKWARD_FACTOR
    } else {
        rider.forward
    };
    dvec3(
        f64::from(rider.strafe * RIDDEN_STRAFE_FACTOR),
        0.0,
        f64::from(forward),
    )
}

impl LivingEntity {
    /// `Entity.getBlockSpeedFactor`, which `MOVEMENT_EFFICIENCY` lerps toward
    /// 1.
    pub fn block_speed_factor(&self, world: CollisionWorld<'_>, tags: &BlockTags) -> f32 {
        let factor =
            entity_block_speed_factor(*self.position, self.ridden.supporting_block, world, tags);
        let efficiency = attribute(self, AttributeKind::MovementEfficiency) as f32;
        factor + efficiency * (1.0 - factor)
    }

    /// Sets `Entity.setRot` and a mount's body and head to `look`'s yaw, as
    /// `AbstractHorse.tickRidden` does.
    pub fn face_as_ridden(&mut self, look: LookDirection) {
        self.look_dir = look;
        self.prev_look_dir = LookDirection::new(look.y_rot_deg(), self.prev_look_dir.x_rot_deg());
        self.body_y_rot_deg = look.y_rot_deg();
        self.head_y_rot_deg = look.y_rot_deg();
    }

    /// `EntityTypeTags.CAN_FLOAT_WHILE_RIDDEN`: which mounts the fluid travel
    /// floats at the surface.
    pub fn can_float_while_ridden(&self) -> bool {
        pomme_registry::tags::entities::CAN_FLOAT_WHILE_RIDDEN.contains(&self.entity_type)
    }

    /// `PowderSnowBlock.canEntityWalkOnPowderSnow`: the
    /// `POWDER_SNOW_WALKABLE_MOBS` tag, or leather boots on a living entity.
    pub(crate) fn can_walk_on_powder_snow(&self) -> bool {
        pomme_registry::tags::entities::POWDER_SNOW_WALKABLE_MOBS.contains(&self.entity_type)
            || matches!(
                self.equipment(EquipmentSlot::Feet),
                Some(ItemStack::Present(data)) if data.kind == ItemKind::LeatherBoots
            )
    }

    /// `Entity.isInPowderSnow` for the mount's current box: any overlapped
    /// cell holds a powder-snow block.
    fn probe_powder_snow(&self, world: CollisionWorld<'_>) -> bool {
        let hull = living_entity_aabb(self);
        let x0 = hull.min.x.floor() as i32;
        let x1 = hull.max.x.ceil() as i32;
        let y0 = hull.min.y.floor() as i32;
        let y1 = hull.max.y.ceil() as i32;
        let z0 = hull.min.z.floor() as i32;
        let z1 = hull.max.z.ceil() as i32;
        (x0..x1).any(|x| {
            (y0..y1).any(|y| {
                (z0..z1).any(|z| world.block_data(BlockPos::new(x, y, z)).id() == "powder_snow")
            })
        })
    }
}

/// `Entity.updateFluidInteraction`'s water and lava contact, which also push.
pub fn update_fluids(mob: &mut LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) {
    let bounds = living_entity_aabb(mob);
    let water: FluidContact = water_contact(world.chunks, world.block_state_table, tags, &bounds);
    mob.ridden.water_height = water.height;
    mob.is_in_water = water.height > 0.0;
    mob.velocity += water.current_impulse(mob.velocity, false);

    let lava: FluidContact = fluid_contact(
        world.chunks,
        world.block_state_table,
        tags,
        &bounds,
        FluidKind::Lava,
    );
    mob.ridden.lava_height = lava.height;
    mob.velocity += lava.fluid_current_impulse(mob.velocity, false, LAVA_CURRENT_SCALE);
}

/// `LivingEntity.aiStep` zeroing a tiny velocity.
pub fn zero_tiny_velocity(mob: &mut LivingEntity) {
    let v = &mut mob.velocity;
    for axis in [&mut v.x, &mut v.y, &mut v.z] {
        if axis.abs() < 0.003 {
            *axis = 0.0;
        }
    }
}

/// `LivingEntity.travel` for a mount a player controls, with `input` the
/// (strafe, up, forward) it was given.
pub fn travel(mob: &mut LivingEntity, input: DVec3, world: CollisionWorld<'_>, tags: &BlockTags) {
    if mob.is_in_water {
        travel_in_water(mob, input, world, tags);
    } else if mob.ridden.lava_height > 0.0 {
        travel_in_lava(mob, input, world, tags);
    } else {
        travel_in_air(mob, input, world, tags);
    }
    // `Entity.checkInsideBlocks` sets `isInPowderSnow` after the move; the
    // next tick's `baseTick` copies it to `wasInPowderSnow`.
    mob.ridden.in_powder_snow = mob.probe_powder_snow(world);
}

/// `Entity.baseTick`'s `wasInPowderSnow = isInPowderSnow`, before the mount
/// moves this tick.
pub fn begin_tick(mob: &mut LivingEntity) {
    mob.ridden.was_in_powder_snow = mob.ridden.in_powder_snow;
}

fn gravity(mob: &LivingEntity) -> f64 {
    if mob.ridden.no_gravity {
        0.0
    } else {
        attribute(mob, AttributeKind::Gravity)
    }
}

/// `LivingEntity.onClimbable` for a mount, from its feet position.
fn on_climbable(mob: &LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) -> bool {
    on_climbable_at(
        *mob.position,
        mob.is_fall_flying,
        false,
        world.chunks,
        world.block_state_table,
        tags,
    )
}

/// `LivingEntity.handleOnClimbable`: cap the mount's velocity while it
/// climbs (it never sneak-holds a ladder: `isShiftKeyDown` is the player's).
fn handle_on_climbable(mob: &mut LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) {
    let Some(state) = climbable_state_at(
        *mob.position,
        mob.is_fall_flying,
        world.chunks,
        world.block_state_table,
        tags,
    ) else {
        return;
    };
    // `resetFallDistance` is server-side fall damage, which a mount's client
    // sim doesn't track.
    let id = world.block_state_table.block_state_data(state).id();
    clamp_climbable_velocity(&mut mob.velocity, id, false);
}

/// `LivingEntity.moveRelative`.
fn move_relative(mob: &mut LivingEntity, input: DVec3, speed: f32) {
    let (sin, cos) = vanilla_yaw_sin_cos(mob.look_dir.y_rot_deg());
    let (x, z) = movement_delta(input.z as f32, input.x as f32, speed, sin, cos);
    mob.velocity.x += x;
    mob.velocity.z += z;
}

/// `LivingEntity.getFrictionInfluencedSpeed`.
fn friction_influenced_speed(mob: &LivingEntity, block_friction: f32) -> f32 {
    if !mob.on_ground {
        return mob.ridden.speed * RIDDEN_FLYING_SPEED_FACTOR;
    }
    if f64::from(block_friction) > 0.6 {
        mob.ridden.speed
            * (GROUND_ACCEL_FACTOR / (block_friction * block_friction * block_friction))
    } else {
        mob.ridden.speed
    }
}

fn travel_in_air(
    mob: &mut LivingEntity,
    input: DVec3,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) {
    let below = on_pos_of(
        *mob.position,
        mob.ridden.supporting_block,
        world,
        tags,
        0.500_001,
    );
    let block_friction = if mob.on_ground {
        modified_friction(
            world.block_data(below).movement_friction(),
            attribute(mob, AttributeKind::FrictionModifier) as f32,
        )
    } else {
        1.0
    };
    move_relative(mob, input, friction_influenced_speed(mob, block_friction));
    handle_on_climbable(mob, world, tags);
    move_mob(mob, world, tags);
    if mob.ridden.horizontal_collision
        && (on_climbable(mob, world, tags)
            || mob.ridden.was_in_powder_snow && mob.can_walk_on_powder_snow())
    {
        mob.velocity.y = CLIMB_UP_VELOCITY;
    }
    let loaded_below = world.chunks.get_chunk(&ChunkPos::new(
        mob.position.x.floor() as i32 >> 4,
        mob.position.z.floor() as i32 >> 4,
    ));
    let y = if loaded_below.is_some() {
        mob.velocity.y - gravity(mob)
    } else if mob.position.y > f64::from(world.chunks.min_y()) {
        -0.1
    } else {
        0.0
    };
    let modifier = attribute(mob, AttributeKind::AirDragModifier) as f32;
    let horizontal = block_friction * modified_friction(HORIZONTAL_DRAG, modifier);
    let vertical = modified_friction(VERTICAL_DRAG, modifier);
    mob.velocity = dvec3(
        mob.velocity.x * f64::from(horizontal),
        y * f64::from(vertical),
        mob.velocity.z * f64::from(horizontal),
    );
}

fn travel_in_water(
    mob: &mut LivingEntity,
    input: DVec3,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) {
    let falling = mob.velocity.y <= 0.0;
    let old_y = mob.position.y;
    let base_gravity = gravity(mob);
    let mut slow_down = if mob.is_sprinting {
        SPRINTING_WATER_SLOW_DOWN
    } else {
        WATER_SLOW_DOWN
    };
    let mut speed = WATER_SPEED;
    let mut efficiency = attribute(mob, AttributeKind::WaterMovementEfficiency) as f32;
    if !mob.on_ground {
        efficiency *= 0.5;
    }
    if efficiency > 0.0 {
        slow_down += (WATER_WALKER_SLOW_DOWN - slow_down) * efficiency;
        speed += (mob.ridden.speed - speed) * efficiency;
    }
    move_relative(mob, input, speed);
    move_mob(mob, world, tags);
    let mut movement_y = mob.velocity.y;
    if mob.ridden.horizontal_collision && on_climbable(mob, world, tags) {
        movement_y = CLIMB_UP_VELOCITY;
    }
    let movement = dvec3(
        mob.velocity.x * f64::from(slow_down),
        movement_y * f64::from(WATER_VERTICAL_DRAG),
        mob.velocity.z * f64::from(slow_down),
    );
    mob.velocity = dvec3(
        movement.x,
        water_falling_adjusted_y(movement.y, base_gravity, falling, mob.is_sprinting),
        movement.z,
    );
    jump_out_of_fluid(mob, old_y, world);
    // `floatInLiquidWhileRidden` reads `FluidTags.ENTITY_FLOATABLE`, water
    // only, so lava never floats a mount.
    if mob.can_float_while_ridden() && mob.ridden.water_height > FLUID_JUMP_THRESHOLD {
        mob.velocity.y += FLOAT_ACCELERATION;
    }
}

/// `LivingEntity.travelInLava`: slower movement, a shallow drag with the
/// falling adjustment, and lava's quarter gravity.
fn travel_in_lava(
    mob: &mut LivingEntity,
    input: DVec3,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) {
    let falling = mob.velocity.y <= 0.0;
    let old_y = mob.position.y;
    let base_gravity = gravity(mob);
    move_relative(mob, input, LAVA_SPEED);
    move_mob(mob, world, tags);
    if mob.ridden.lava_height <= FLUID_JUMP_THRESHOLD {
        let dragged = dvec3(
            mob.velocity.x * f64::from(LAVA_SHALLOW_HORIZONTAL_DRAG),
            mob.velocity.y * f64::from(LAVA_SHALLOW_VERTICAL_DRAG),
            mob.velocity.z * f64::from(LAVA_SHALLOW_HORIZONTAL_DRAG),
        );
        mob.velocity.y =
            water_falling_adjusted_y(dragged.y, base_gravity, falling, mob.is_sprinting);
        mob.velocity.x = dragged.x;
        mob.velocity.z = dragged.z;
    } else {
        mob.velocity = dvec3(
            mob.velocity.x * f64::from(LAVA_DEEP_DRAG),
            mob.velocity.y * f64::from(LAVA_DEEP_DRAG),
            mob.velocity.z * f64::from(LAVA_DEEP_DRAG),
        );
    }
    if base_gravity != 0.0 {
        mob.velocity.y -= base_gravity / 4.0;
    }
    jump_out_of_fluid(mob, old_y, world);
}

fn jump_out_of_fluid(mob: &mut LivingEntity, old_y: f64, world: CollisionWorld<'_>) {
    if !mob.ridden.horizontal_collision {
        return;
    }
    let v = mob.velocity;
    let rise = f64::from(JUMP_OUT_OF_FLUID_HEIGHT) - mob.position.y + old_y;
    let shifted = living_entity_aabb(mob).offset(dvec3(v.x, v.y + rise, v.z));
    if no_collision(world, &shifted, &CollisionContext::position(mob.position.y))
        && !contains_any_liquid(world, &shifted)
    {
        mob.velocity.y = f64::from(JUMP_OUT_OF_FLUID_SPEED);
    }
}

/// `Entity.move(SELF, deltaMovement)`: stepping up its `STEP_HEIGHT`, the
/// collided axes stopped or bounced, then the block speed factor.
pub fn move_mob(mob: &mut LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) {
    let delta = mob.velocity;
    let ctx = CollisionContext::position(mob.position.y);
    let step_height = attribute(mob, AttributeKind::StepHeight);
    let (movement, _) = resolve_collision(
        world,
        living_entity_aabb(mob),
        delta.into(),
        step_height,
        mob.on_ground,
        &ctx,
    );
    if movement.length_squared() > 1.0e-7
        || delta.length_squared() - movement.length_squared() < 1.0e-7
    {
        *mob.position += movement;
    }
    let [x_collision, vertical_collision, z_collision] = collided_axes(delta, movement);
    let below = vertical_collision && delta.y < 0.0;
    mob.on_ground = below;
    mob.ridden.horizontal_collision = x_collision || z_collision;
    let hull = living_entity_aabb(mob);
    let position = *mob.position;
    let state = &mut mob.ridden;
    check_supporting_block(
        &mut state.supporting_block,
        &mut state.on_ground_no_blocks,
        world,
        position,
        &hull,
        below,
        movement,
        &ctx,
    );
    if vertical_collision || x_collision || z_collision {
        let effect_pos = on_pos_of(position, mob.ridden.supporting_block, world, tags, 0.2);
        let landing =
            below.then(|| block_bounce(world.block_data(effect_pos), tags).map(f64::from));
        let modifier = attribute(mob, AttributeKind::AirDragModifier) as f32;
        let bouncer = Bouncer {
            bounciness: attribute(mob, AttributeKind::Bounciness),
            gravity: gravity(mob),
            air_drag: f64::from(modified_friction(VERTICAL_DRAG, modifier)),
            suppressing: false,
        };
        mob.velocity = restitute_after_collisions(
            mob.velocity,
            [x_collision, vertical_collision, z_collision],
            movement,
            landing,
            bouncer,
        );
    }
    let speed_factor = f64::from(mob.block_speed_factor(world, tags));
    mob.velocity.x *= speed_factor;
    mob.velocity.z *= speed_factor;
}

#[cfg(test)]
pub(crate) mod test_support {
    use pomme_item::ItemStack;
    use pomme_registry::builtin::{EntityKind, ItemKind};

    use super::*;
    use crate::entity::components::Position;
    use crate::world::block::BlockStateTable;
    use crate::world::chunk::ChunkStore;

    pub(crate) fn stone_floor() -> (ChunkStore, BlockStateTable) {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        (store, table)
    }

    pub(crate) fn saddled_mount(kind: EntityKind) -> LivingEntity {
        let mut mount = LivingEntity::new(
            kind,
            Position::new(0.5, 60.0, 0.5),
            LookDirection::new(0.0, 0.0),
            uuid::Uuid::from_u128(1),
        );
        mount.set_equipment(EquipmentSlot::Saddle, ItemStack::new(ItemKind::Saddle, 1));
        mount
    }

    pub(crate) fn ride(
        mount: &mut LivingEntity,
        (store, table): &(ChunkStore, BlockStateTable),
        ticks: usize,
    ) {
        let tags = BlockTags::default();
        for _ in 0..ticks {
            let world = CollisionWorld::new(store, *table);
            if crate::entity::is_camel(mount.entity_type) {
                crate::entity::camel::tick_ridden(mount, world, &tags);
            } else {
                crate::entity::horse::tick_ridden(mount, world, &tags);
            }
        }
    }

    pub(crate) fn pressing_forward() -> Rider {
        Rider {
            forward: 1.0,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::EntityKind;

    use super::*;
    use crate::entity::components::Position;
    use crate::world::block::BlockStateTable;
    use crate::world::chunk::ChunkStore;

    fn camel_at(feet_y: f64) -> LivingEntity {
        LivingEntity::new(
            EntityKind::Camel,
            Position::new(0.5, feet_y, 0.5),
            LookDirection::new(0.0, 0.0),
            uuid::Uuid::from_u128(1),
        )
    }

    #[test]
    fn unloaded_chunks_cap_falling_instead_of_applying_gravity() {
        let store = ChunkStore::with_origin_chunk();
        let table = BlockStateTable::native();
        let tags = BlockTags::default();
        let mut camel = camel_at(60.0);
        camel.position = Position::new(17.0, 60.0, 0.5);
        camel.velocity.y = -1.0;
        travel_in_air(
            &mut camel,
            DVec3::ZERO,
            CollisionWorld::new(&store, table),
            &tags,
        );
        assert!((camel.velocity.y + f64::from(0.098_f32)).abs() < 1.0e-9);

        camel.position.y = f64::from(store.min_y());
        camel.velocity.y = -1.0;
        travel_in_air(
            &mut camel,
            DVec3::ZERO,
            CollisionWorld::new(&store, table),
            &tags,
        );
        assert_eq!(camel.velocity.y, 0.0);
    }

    /// `Entity.isFree` rejects a destination holding any liquid, so a
    /// climb-out into water is refused and the vertical speed is left alone.
    #[test]
    fn a_liquid_at_the_destination_blocks_the_fluid_jump_out() {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        let water = table.find_state("water", &[]);
        for y in 60..64 {
            store.set_block_state(0, y, 0, water, table);
        }
        let mut camel = camel_at(60.0);
        camel.ridden.horizontal_collision = true;
        camel.velocity = dvec3(0.0, 0.1, 0.0);
        jump_out_of_fluid(&mut camel, 60.0, CollisionWorld::new(&store, table));
        assert_ne!(camel.velocity.y, f64::from(JUMP_OUT_OF_FLUID_SPEED));
    }

    /// Without a liquid in the way, the same collision does force the jump
    /// out's .3 rise.
    #[test]
    fn a_clear_liquidless_destination_allows_the_fluid_jump_out() {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        let mut camel = camel_at(60.0);
        camel.ridden.horizontal_collision = true;
        camel.velocity = dvec3(0.0, 0.1, 0.0);
        jump_out_of_fluid(&mut camel, 60.0, CollisionWorld::new(&store, table));
        assert_eq!(camel.velocity.y, f64::from(JUMP_OUT_OF_FLUID_SPEED));
    }
}
