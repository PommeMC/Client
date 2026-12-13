//! The client half of vanilla `AbstractHorse`'s ridden movement: the rotation,
//! input and jump the controlling player drives, for the horses and the
//! chested donkey/mule (their movement is shared; only inventories differ).

use super::components::LookDirection;
use super::ridden::{self, Rider, attribute};
use super::{EquipmentSlot, LivingEntity};
use crate::attribute::AttributeKind;
use crate::physics::collision::CollisionWorld;
use crate::physics::movement::vanilla_yaw_sin_cos;
use crate::world::block::BlockTags;

/// `AbstractHorse.onPlayerJump`: a saddled horse takes the charge as its next
/// jump. A negative amount only resets the scale; `allowStandSliding` and the
/// rear are left for `standIfPossible`/the sync loop, which this client leaves
/// to the server.
pub fn on_player_jump(horse: &mut LivingEntity, amount: i32) {
    if horse.equipment(EquipmentSlot::Saddle).is_none() {
        return;
    }
    let amount = if amount < 0 {
        0
    } else {
        horse.ridden.allow_stand_sliding = true;
        amount
    };
    horse.ridden.jump_pending_scale = ridden::player_jump_pending_scale(amount);
}

/// `AbstractHorse.canJump`.
pub fn can_jump(saddled: bool) -> bool {
    saddled
}

/// `AbstractHorse.getRiddenInput` under the horse's `getRiddenInput`: it holds
/// still while rearing on the ground with no charge unless it may slide.
fn ridden_input(horse: &LivingEntity, rider: Rider) -> glam::DVec3 {
    if horse.on_ground
        && horse.ridden.jump_pending_scale == 0.0
        && horse.is_standing
        && !horse.ridden.allow_stand_sliding
    {
        return glam::DVec3::ZERO;
    }
    ridden::ridden_input(rider)
}

/// `AbstractHorse.executeRidersJump`: replace the vertical speed with the
/// charge's jump power, then lean into a forward push.
fn execute_riders_jump(
    horse: &mut LivingEntity,
    amount: f32,
    forward: bool,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) {
    let impulse = ridden::get_jump_power(horse, amount, world, tags);
    horse.velocity.y = f64::from(impulse);
    if forward {
        let (sin, cos) = vanilla_yaw_sin_cos(horse.look_dir.y_rot_deg());
        horse.velocity.x += f64::from(-0.4 * sin * amount);
        horse.velocity.z += f64::from(0.4 * cos * amount);
    }
}

/// `AbstractHorse.tickRidden` through `LivingEntity.travelRidden` for the
/// horse the local player steers.
pub fn tick_ridden(horse: &mut LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) {
    horse.save_previous_state();
    ridden::begin_tick(horse);
    ridden::update_fluids(horse, world, tags);
    ridden::zero_tiny_velocity(horse);
    // `AbstractHorse.aiStep`: `allowStandSliding` is cleared once the rear
    // ends (the equine flag byte's 0x20).
    if !horse.is_standing {
        horse.ridden.allow_stand_sliding = false;
    }
    let rider = horse.ridden.rider;
    let input = ridden_input(horse, rider);
    let look = LookDirection::new(
        rider.look.y_rot_deg(),
        rider.look.x_rot_deg() * ridden::RIDDEN_PITCH_FACTOR,
    );
    horse.face_as_ridden(look);
    if horse.on_ground {
        let pending = horse.ridden.jump_pending_scale;
        if pending > 0.0 {
            execute_riders_jump(horse, pending, input.z > 0.0, world, tags);
        }
        horse.ridden.jump_pending_scale = 0.0;
    }
    horse.ridden.speed = attribute(horse, AttributeKind::MovementSpeed) as f32;
    ridden::travel(horse, input, world, tags);
}

#[cfg(test)]
mod tests {
    use pomme_item::ItemStack;
    use pomme_registry::builtin::{EntityKind, ItemKind};

    use super::*;
    use crate::entity::components::Position;
    use crate::world::block::BlockStateTable;
    use crate::world::chunk::ChunkStore;

    fn stone_floor() -> (ChunkStore, BlockStateTable) {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        (store, table)
    }

    fn saddled(kind: EntityKind) -> LivingEntity {
        let mut horse = LivingEntity::new(
            kind,
            Position::new(0.5, 60.0, 0.5),
            LookDirection::new(0.0, 0.0),
            uuid::Uuid::from_u128(1),
        );
        horse.set_equipment(EquipmentSlot::Saddle, ItemStack::new(ItemKind::Saddle, 1));
        horse
    }

    fn ride(
        horse: &mut LivingEntity,
        (store, table): &(ChunkStore, BlockStateTable),
        ticks: usize,
    ) {
        let tags = BlockTags::default();
        for _ in 0..ticks {
            tick_ridden(horse, CollisionWorld::new(store, *table), &tags);
        }
    }

    fn pressing_forward() -> Rider {
        Rider {
            forward: 1.0,
            ..Default::default()
        }
    }

    #[test]
    fn base_attributes_follow_the_horse_family() {
        let speed = |kind| attribute(&saddled(kind), AttributeKind::MovementSpeed);
        let jump = |kind| attribute(&saddled(kind), AttributeKind::JumpStrength);
        assert_eq!(speed(EntityKind::Horse), f64::from(0.225_f32));
        assert_eq!(jump(EntityKind::Horse), f64::from(0.7_f32));
        assert_eq!(speed(EntityKind::SkeletonHorse), f64::from(0.2_f32));
        assert_eq!(speed(EntityKind::ZombieHorse), f64::from(0.225_f32));
        assert_eq!(speed(EntityKind::Donkey), f64::from(0.175_f32));
        assert_eq!(jump(EntityKind::Donkey), f64::from(0.5_f32));
        assert_eq!(speed(EntityKind::Mule), f64::from(0.175_f32));
        assert_eq!(jump(EntityKind::Mule), f64::from(0.5_f32));
    }

    #[test]
    fn a_horse_walks_the_way_its_rider_faces() {
        let floor = stone_floor();
        let mut horse = saddled(EntityKind::Horse);
        horse.ridden.rider = pressing_forward();
        ride(&mut horse, &floor, 20);
        assert!(horse.position.z > 1.5, "z={}", horse.position.z);
        assert_eq!(horse.position.x, 0.5);
        assert!(horse.on_ground);
        assert_eq!(horse.position.y, 60.0);
    }

    #[test]
    fn a_charged_jump_lifts_and_leans_forward() {
        let floor = stone_floor();
        let mut horse = saddled(EntityKind::Horse);
        horse.ridden.rider = pressing_forward();
        ride(&mut horse, &floor, 2);
        on_player_jump(&mut horse, 100);
        assert_eq!(horse.ridden.jump_pending_scale, 1.0);
        ride(&mut horse, &floor, 1);
        assert!(horse.velocity.y > 0.6, "vy={}", horse.velocity.y);
        assert!(horse.position.z > 0.5 + 0.3, "z={}", horse.position.z);
        on_player_jump(&mut horse, 100);
        assert_eq!(horse.ridden.jump_pending_scale, 0.0);
    }

    #[test]
    fn a_standing_horse_holds_still_until_it_may_slide() {
        let floor = stone_floor();
        let mut horse = saddled(EntityKind::Horse);
        horse.is_standing = true;
        horse.ridden.rider = pressing_forward();
        ride(&mut horse, &floor, 10);
        assert_eq!(horse.position.z, 0.5);
        horse.ridden.allow_stand_sliding = true;
        ride(&mut horse, &floor, 10);
        assert!(horse.position.z > 0.5);
    }
}
