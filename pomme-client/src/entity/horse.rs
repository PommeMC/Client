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
fn refusal_to_move(horse: &LivingEntity) -> bool {
    horse.on_ground
        && horse.ridden.jump_pending_scale == 0.0
        && horse.is_standing
        && !horse.ridden.allow_stand_sliding
}

fn ridden_input(horse: &LivingEntity, rider: Rider) -> glam::DVec3 {
    if refusal_to_move(horse) {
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
    // `LivingEntity.aiStep` clears the previous tick's `jumping` under
    // `isImmobile`, which is always true for a saddled horse its player rides
    // (`AbstractHorse.isImmobile`). `tickRidden`'s `!isJumping()` guard below
    // therefore never sees a stale flag; it only stops a second execute in the
    // same tick.
    horse.ridden.jumping = false;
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
    // A rearing horse that refuses to move keeps no horizontal momentum
    // (`AbstractHorse.isImmobile` only zeroes the AI input, so the port
    // zeroes the velocity the rider's keys left). Before the jump so a
    // charge's own impulse survives.
    if refusal_to_move(horse) {
        horse.velocity.x = 0.0;
        horse.velocity.z = 0.0;
    }
    if horse.on_ground {
        let pending = horse.ridden.jump_pending_scale;
        if pending > 0.0 && !horse.ridden.jumping {
            execute_riders_jump(horse, pending, input.z > 0.0, world, tags);
            horse.ridden.jumping = true;
        }
        horse.ridden.jump_pending_scale = 0.0;
    }
    horse.ridden.speed = attribute(horse, AttributeKind::MovementSpeed) as f32;
    ridden::travel(horse, input, world, tags);
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::EntityKind;

    use crate::entity::ridden::test_support::{pressing_forward, ride, saddled_mount, stone_floor};
    use super::*;

    #[test]
    fn base_attributes_follow_the_horse_family() {
        let speed = |kind| attribute(&saddled_mount(kind), AttributeKind::MovementSpeed);
        let jump = |kind| attribute(&saddled_mount(kind), AttributeKind::JumpStrength);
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
        let mut horse = saddled_mount(EntityKind::Horse);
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
        let mut horse = saddled_mount(EntityKind::Horse);
        horse.ridden.rider = pressing_forward();
        ride(&mut horse, &floor, 2);
        on_player_jump(&mut horse, 100);
        assert_eq!(horse.ridden.jump_pending_scale, 1.0);
        ride(&mut horse, &floor, 1);
        let launch_vy = horse.velocity.y;
        assert!(launch_vy > 0.6, "vy={launch_vy}");
        assert!(horse.position.z > 0.5 + 0.3, "z={}", horse.position.z);

        on_player_jump(&mut horse, 100);
        assert_eq!(horse.ridden.jump_pending_scale, 1.0);
        ride(&mut horse, &floor, 1);
        assert!(
            horse.velocity.y < launch_vy,
            "second charge must not re-launch: {launch_vy} -> {}",
            horse.velocity.y
        );
    }

    #[test]
    fn only_a_landed_horse_consumes_a_second_charge() {
        let floor = stone_floor();
        let mut horse = saddled_mount(EntityKind::Horse);
        horse.ridden.rider = pressing_forward();
        ride(&mut horse, &floor, 2);
        on_player_jump(&mut horse, 100);
        ride(&mut horse, &floor, 1);
        assert!(!horse.on_ground);
        // Midair, a charge only waits: `tickRidden` executes it on the ground.
        on_player_jump(&mut horse, 100);
        ride(&mut horse, &floor, 1);
        assert_eq!(horse.ridden.jump_pending_scale, 1.0);
        while !horse.on_ground {
            ride(&mut horse, &floor, 1);
        }
        assert!(horse.velocity.y < 0.7);
        // The landing tick keeps the charge; the next grounded tick uses it.
        assert_eq!(horse.ridden.jump_pending_scale, 1.0);
        ride(&mut horse, &floor, 1);
        assert_eq!(horse.ridden.jump_pending_scale, 0.0);
        assert!(horse.velocity.y > 0.6, "vy={}", horse.velocity.y);
    }

    #[test]
    fn a_standing_horse_holds_still_until_it_may_slide() {
        let floor = stone_floor();
        let mut horse = saddled_mount(EntityKind::Horse);
        // A rearing horse has landed: `move_mob` only reports `on_ground` from
        // a downward move that reaches the floor, so settle it over two ticks
        // before the rider's keys are read.
        horse.is_standing = true;
        ride(&mut horse, &floor, 2);
        horse.ridden.rider = pressing_forward();
        horse.velocity = glam::dvec3(0.3, 0.0, 0.4);
        ride(&mut horse, &floor, 10);
        assert_eq!(horse.position.z, 0.5);
        assert_eq!(horse.position.x, 0.5);
        horse.ridden.allow_stand_sliding = true;
        ride(&mut horse, &floor, 10);
        assert!(horse.position.z > 0.5);
    }

    #[test]
    fn a_standing_horse_still_jumps_on_a_charge() {
        let floor = stone_floor();
        let mut horse = saddled_mount(EntityKind::Horse);
        horse.is_standing = true;
        horse.ridden.rider = pressing_forward();
        on_player_jump(&mut horse, 100);
        ride(&mut horse, &floor, 1);
        assert!(horse.velocity.y > 0.6, "vy={}", horse.velocity.y);
    }
}
