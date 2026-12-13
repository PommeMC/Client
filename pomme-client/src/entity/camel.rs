//! The client half of vanilla `Camel`: the synced dash flag and pose tick,
//! the dash cooldown, and the five `AnimationState` clocks
//! `setupAnimationStates` drives.

use glam::{DVec3, dvec3};

use super::components::LookDirection;
use super::dimensions::EntityDimensions;
use super::ridden::{self, Rider, attribute};
use super::{EquipmentSlot, LivingEntity, POSE_SITTING};
use crate::attribute::AttributeKind;
use crate::physics::collision::CollisionWorld;
use crate::physics::movement::{mth_cos, mth_sin, view_vector};
use crate::util::java_normalize;
use crate::world::block::BlockTags;

/// `Camel.DASH_COOLDOWN_TICKS`.
const DASH_COOLDOWN_TICKS: i32 = 55;
/// `Camel.SITDOWN_DURATION_TICKS`.
const SITDOWN_DURATION_TICKS: i64 = 40;
/// `Camel.STANDUP_DURATION_TICKS`.
const STANDUP_DURATION_TICKS: i64 = 52;
/// The dash cooldown below which landing ends a dash.
const DASH_LANDING_COOLDOWN_TICKS: i32 = 50;
/// `Camel.setupAnimationStates`' idle timeout: `nextInt(40) + 80`.
const IDLE_MINIMAL_DURATION_TICKS: u32 = 80;
const IDLE_RANDOM_DURATION_TICKS: u32 = 40;
/// `Camel.DASH_VERTICAL_MOMENTUM`.
const DASH_VERTICAL_MOMENTUM: f32 = 1.4285;
/// `Camel.DASH_HORIZONTAL_MOMENTUM`.
const DASH_HORIZONTAL_MOMENTUM: f32 = 22.2222;
/// `Camel.RUNNING_SPEED_BONUS`.
const RUNNING_SPEED_BONUS: f32 = 0.1;
/// `Camel.getPassengerAttachmentPoint`'s offsets along the camel.
const DRIVER_OFFSET: f32 = 0.5;
const SECOND_RIDER_OFFSET: f32 = -0.7;
const ANIMAL_RIDER_OFFSET: f32 = 0.2;
/// `Camel.getBodyAnchorAnimationYOffset`.
const ADULT_SIT_Y_OFFSET: f64 = 0.375;
const BABY_SIT_Y_OFFSET: f64 = 0.09375;
const SITTING_HEIGHT_DROP: f32 = 0.2;
const SITTING_DOWN_HALF_POINT: f32 = 28.0;
const SITTING_DOWN_FLEX_FRONT: f32 = 0.5;
const SITTING_DOWN_FLEX_BACK: f32 = 0.1;
const STANDING_UP_HALF_POINT_FRONT: f32 = 24.0;
const STANDING_UP_HALF_POINT_BACK: f32 = 32.0;
const STANDING_UP_FLEX_FRONT: f32 = 0.6;
const STANDING_UP_FLEX_BACK: f32 = 0.35;
/// `Camel.SITTING_HEIGHT_DIFFERENCE`.
const SITTING_HEIGHT_DIFFERENCE: f32 = 1.43;
/// `Camel.getAgeScale`.
const BABY_AGE_SCALE: f32 = 0.6;
/// `Camel.getLeashOffset`'s drop below the body anchor.
const LEASH_ANCHOR_DROP: f32 = 0.2;
/// `Camel.getLeashOffset`'s reach forward along the body.
const LEASH_FORWARD_FRACTION: f32 = 0.56;
/// `Camel.BABY_STANDING_DIMENSIONS`.
const BABY_STANDING_DIMENSIONS: (f32, f32) = (0.95, 1.4);
/// `Camel.BABY_SITTING_DIMENSIONS`.
const BABY_SITTING_DIMENSIONS: (f32, f32) = (0.95, 0.425);

/// `Camel.getAgeScale`.
fn age_scale(is_baby: bool) -> f32 {
    if is_baby { BABY_AGE_SCALE } else { 1.0 }
}

/// `Camel.getDefaultDimensions`: a baby's own sizes in either pose, an adult
/// sitting lower than the type's.
pub fn dimensions(camel: &CamelSim, is_baby: bool, adult: EntityDimensions) -> EntityDimensions {
    let (width, height) = match (camel.pose_sitting(), is_baby) {
        (true, true) => BABY_SITTING_DIMENSIONS,
        (true, false) => (adult.width, adult.height - SITTING_HEIGHT_DIFFERENCE),
        (false, true) => BABY_STANDING_DIMENSIONS,
        (false, false) => (adult.width, adult.height),
    };
    EntityDimensions::scalable(width, height)
}

/// `Camel.onPlayerJump`: a saddled camel standing on the ground whose dash
/// is ready takes the charge as its next dash.
pub fn on_player_jump(camel: &mut LivingEntity, amount: i32) {
    let saddled = camel.equipment(EquipmentSlot::Saddle).is_some();
    if saddled && camel.camel.jump_cooldown() <= 0 && camel.on_ground {
        camel.ridden.jump_pending_scale = ridden::player_jump_pending_scale(amount.max(0));
    }
}

/// `AbstractHorse.getRiddenInput` under `Camel.getRiddenInput`.
fn ridden_input(camel: &LivingEntity, rider: Rider) -> DVec3 {
    if camel.camel.refuse_to_move() {
        return DVec3::ZERO;
    }
    ridden::ridden_input(rider)
}

/// `Camel.executeRidersJump`: the dash.
fn execute_riders_jump(
    camel: &mut LivingEntity,
    amount: f32,
    world: CollisionWorld<'_>,
    tags: &BlockTags,
) {
    let jump_power = ridden::get_jump_power(camel, 1.0, world, tags);
    let look = view_vector(camel.look_dir.x_rot_deg(), camel.look_dir.y_rot_deg());
    let horizontal = java_normalize(dvec3(look.x, 0.0, look.z));
    let speed = attribute(camel, AttributeKind::MovementSpeed);
    let factor = camel.block_speed_factor(world, tags);
    camel.velocity += horizontal
        * (f64::from(DASH_HORIZONTAL_MOMENTUM * amount) * speed * f64::from(factor))
        + dvec3(
            0.0,
            f64::from(DASH_VERTICAL_MOMENTUM * amount) * f64::from(jump_power),
            0.0,
        );
    camel.camel.start_dash();
}

/// `Camel.tick` through `LivingEntity.travelRidden` for the camel the local
/// player steers: its rotation, dash and stand-up from the rider, then its
/// movement.
pub fn tick_ridden(camel: &mut LivingEntity, world: CollisionWorld<'_>, tags: &BlockTags) {
    camel.save_previous_state();
    ridden::begin_tick(camel);
    ridden::update_fluids(camel, world, tags);
    ridden::zero_tiny_velocity(camel);
    let rider = camel.ridden.rider;
    let input = ridden_input(camel, rider);
    let look = if camel.camel.refuse_to_move() {
        camel.look_dir
    } else {
        LookDirection::new(
            rider.look.y_rot_deg(),
            rider.look.x_rot_deg() * ridden::RIDDEN_PITCH_FACTOR,
        )
    };
    camel.face_as_ridden(look);
    if camel.on_ground {
        let pending = camel.ridden.jump_pending_scale;
        if pending > 0.0 {
            execute_riders_jump(camel, pending, world, tags);
        }
        camel.ridden.jump_pending_scale = 0.0;
    }
    if rider.forward > 0.0 && camel.camel.is_sitting() && !camel.camel.is_in_pose_transition() {
        camel.camel.stand_up();
    }
    let sprint_bonus = if rider.sprinting && camel.camel.jump_cooldown() == 0 {
        RUNNING_SPEED_BONUS
    } else {
        0.0
    };
    camel.ridden.speed = attribute(camel, AttributeKind::MovementSpeed) as f32 + sprint_bonus;
    if camel.camel.refuse_to_move() && camel.on_ground {
        camel.velocity.x = 0.0;
        camel.velocity.z = 0.0;
    }
    ridden::travel(camel, input, world, tags);
}

/// `Camel`'s client state; an `AnimationState` is its start tick, `None`
/// while stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CamelSim {
    dashing: bool,
    last_pose_change_tick: i64,
    pose: u32,
    /// `Level.getGameTime`, set before each tick.
    pub game_time: i64,
    dash_cooldown: i32,
    idle_timeout: u32,
    pub sit_start: Option<i64>,
    pub sit_pose_start: Option<i64>,
    pub stand_up_start: Option<i64>,
    pub idle_start: Option<i64>,
    pub dash_start: Option<i64>,
}

fn animate_when(state: &mut Option<i64>, condition: bool, tick_count: i64) {
    if !condition {
        *state = None;
    } else if state.is_none() {
        *state = Some(tick_count);
    }
}

impl CamelSim {
    /// `DASH` (data 19); `onSyncedDataUpdated` arms the cooldown unless it
    /// is the first tick.
    pub fn set_dashing(&mut self, dashing: bool, first_tick: bool) {
        self.dashing = dashing;
        if !first_tick && self.dash_cooldown == 0 {
            self.dash_cooldown = DASH_COOLDOWN_TICKS;
        }
    }

    /// `LAST_POSE_CHANGE_TICK` (data 20).
    pub fn set_last_pose_change_tick(&mut self, tick: i64) {
        self.last_pose_change_tick = tick;
    }

    /// `DATA_POSE`.
    pub fn set_pose(&mut self, pose: u32) {
        self.pose = pose;
    }

    /// `getPose() == Pose.SITTING`, which sizes the hitbox.
    pub fn pose_sitting(&self) -> bool {
        self.pose == POSE_SITTING
    }

    /// `isCamelSitting`.
    pub fn is_sitting(&self) -> bool {
        self.last_pose_change_tick < 0
    }

    /// `getPoseTime`.
    fn pose_time(&self) -> i64 {
        self.game_time - self.last_pose_change_tick.abs()
    }

    /// `isCamelVisuallySitting`.
    fn is_visually_sitting(&self) -> bool {
        (self.pose_time() < 0) != self.is_sitting()
    }

    /// `isInPoseTransition`.
    pub fn is_in_pose_transition(&self) -> bool {
        let duration = if self.is_sitting() {
            SITDOWN_DURATION_TICKS
        } else {
            STANDUP_DURATION_TICKS
        };
        self.pose_time() < duration
    }

    /// `isVisuallySittingDown`.
    fn is_visually_sitting_down(&self) -> bool {
        let pose_time = self.pose_time();
        self.is_sitting() && (0..SITDOWN_DURATION_TICKS).contains(&pose_time)
    }

    /// `refuseToMove`.
    pub fn refuse_to_move(&self) -> bool {
        self.is_sitting() || self.is_in_pose_transition()
    }

    /// `getJumpCooldown`.
    pub fn jump_cooldown(&self) -> i32 {
        self.dash_cooldown
    }

    /// `canJump`.
    pub fn can_jump(&self, saddled: bool) -> bool {
        !self.refuse_to_move() && saddled
    }

    /// `executeRidersJump`'s dash: the cooldown and the flag.
    fn start_dash(&mut self) {
        self.dash_cooldown = DASH_COOLDOWN_TICKS;
        self.dashing = true;
    }

    /// `standUp`.
    fn stand_up(&mut self) {
        if self.is_sitting() {
            self.pose = 0;
            self.last_pose_change_tick = self.game_time;
        }
    }

    /// `getBodyAnchorAnimationYOffset` at tick `partial`, for a camel of
    /// `height` and `scale`: where the front or back of its body is while it
    /// sits or gets up.
    fn body_anchor_y_offset(
        &self,
        front: bool,
        partial: f32,
        height: f32,
        scale: f32,
        is_baby: bool,
    ) -> f64 {
        let age_offset = if is_baby {
            BABY_SIT_Y_OFFSET
        } else {
            ADULT_SIT_Y_OFFSET
        };
        let mut offset = f64::from(height) - age_offset;
        let sitting_difference = scale * SITTING_HEIGHT_DIFFERENCE;
        let vertical_drop = sitting_difference - scale * SITTING_HEIGHT_DROP;
        let bottom = sitting_difference - vertical_drop;
        let in_transition = self.is_in_pose_transition();
        let sitting = self.is_sitting();
        if in_transition {
            let duration = if sitting {
                SITDOWN_DURATION_TICKS
            } else {
                STANDUP_DURATION_TICKS
            } as f32;
            let (half, flex) = match (sitting, front) {
                (true, true) => (SITTING_DOWN_HALF_POINT, SITTING_DOWN_FLEX_FRONT),
                (true, false) => (SITTING_DOWN_HALF_POINT, SITTING_DOWN_FLEX_BACK),
                (false, true) => (STANDING_UP_HALF_POINT_FRONT, STANDING_UP_FLEX_FRONT),
                (false, false) => (STANDING_UP_HALF_POINT_BACK, STANDING_UP_FLEX_BACK),
            };
            let pose_time = (self.pose_time() as f32 + partial).clamp(0.0, duration);
            let first_part = pose_time < half;
            let part = if first_part {
                pose_time / half
            } else {
                (pose_time - half) / (duration - half)
            };
            let flex_point = sitting_difference - flex * vertical_drop;
            let lerp = |from: f32, to: f32| from + part * (to - from);
            offset += f64::from(if sitting {
                if first_part {
                    lerp(sitting_difference, flex_point)
                } else {
                    lerp(flex_point, bottom)
                }
            } else if first_part {
                lerp(bottom - sitting_difference, bottom - flex_point)
            } else {
                lerp(bottom - flex_point, 0.0)
            });
        }
        if sitting && !in_transition {
            offset += f64::from(bottom);
        }
        offset
    }

    /// `Camel.getLeashOffset`: the front body anchor, dropped a fifth of the
    /// age scale, and out by the body width's 0.56.
    pub(crate) fn leash_offset(
        &self,
        partial: f32,
        height: f32,
        width: f32,
        is_baby: bool,
    ) -> DVec3 {
        let scale = age_scale(is_baby);
        let y = self.body_anchor_y_offset(true, partial, height, scale, is_baby)
            - f64::from(LEASH_ANCHOR_DROP * scale);
        dvec3(0.0, y, f64::from(width * LEASH_FORWARD_FRACTION))
    }

    /// `getPassengerAttachmentPoint` for passenger `index` of `passengers`,
    /// relative to the camel's feet.
    #[allow(clippy::too_many_arguments)]
    pub fn passenger_attachment(
        &self,
        index: usize,
        passengers: usize,
        passenger_is_animal: bool,
        height: f32,
        scale: f32,
        is_baby: bool,
        y_rot: f32,
    ) -> DVec3 {
        let driver = index == 0;
        let mut offset = DRIVER_OFFSET;
        let y = self.body_anchor_y_offset(driver, 0.0, height, scale, is_baby);
        if passengers > 1 {
            if !driver {
                offset = SECOND_RIDER_OFFSET;
            }
            if passenger_is_animal {
                offset += ANIMAL_RIDER_OFFSET;
            }
        }
        let angle = -y_rot * crate::physics::movement::DEG_TO_RAD;
        let z = f64::from(offset * scale);
        dvec3(
            z * f64::from(mth_sin(angle)),
            y,
            z * f64::from(mth_cos(angle)),
        )
    }

    /// `updateWalkAnimation`'s target speed is zero outside the standing
    /// pose and while the dash animation runs.
    pub fn walk_target_speed(&self, distance: f32) -> f32 {
        if self.pose == 0 && self.dash_start.is_none() {
            (distance * 6.0).min(1.0)
        } else {
            0.0
        }
    }

    /// `resetLastPoseChangeTickToFullStand`.
    fn stand_up_instantly(&mut self) {
        self.pose = 0;
        self.last_pose_change_tick = (self.game_time - STANDUP_DURATION_TICKS - 1).max(0);
    }

    /// `Camel.tick` at vanilla's post-increment `tickCount`.
    pub fn tick(&mut self, tick_count: i64, grounded: bool, in_water: bool) {
        if self.dashing && self.dash_cooldown < DASH_LANDING_COOLDOWN_TICKS && grounded {
            self.dashing = false;
        }
        if self.dash_cooldown > 0 {
            self.dash_cooldown -= 1;
        }
        self.setup_animation_states(tick_count);
        if self.is_sitting() && in_water {
            self.stand_up_instantly();
        }
    }

    fn setup_animation_states(&mut self, tick_count: i64) {
        if self.idle_timeout == 0 {
            self.idle_timeout =
                fastrand::u32(0..IDLE_RANDOM_DURATION_TICKS) + IDLE_MINIMAL_DURATION_TICKS;
            self.idle_start = Some(tick_count);
        } else {
            self.idle_timeout -= 1;
        }
        if self.is_visually_sitting() {
            self.stand_up_start = None;
            self.dash_start = None;
            if self.is_visually_sitting_down() {
                self.sit_start.get_or_insert(tick_count);
                self.sit_pose_start = None;
            } else {
                self.sit_start = None;
                self.sit_pose_start.get_or_insert(tick_count);
            }
        } else {
            self.sit_start = None;
            self.sit_pose_start = None;
            animate_when(&mut self.dash_start, self.dashing, tick_count);
            let standing_up = self.is_in_pose_transition() && self.pose_time() >= 0;
            animate_when(&mut self.stand_up_start, standing_up, tick_count);
        }
    }
}

#[cfg(test)]
mod tests {
    use pomme_item::ItemStack;
    use pomme_registry::builtin::{EntityKind, ItemKind};

    use super::*;
    use crate::entity::components::Position;
    use crate::world::block::BlockStateTable;
    use crate::world::chunk::ChunkStore;

    fn camel_at(last_pose_change_tick: i64, game_time: i64) -> CamelSim {
        CamelSim {
            last_pose_change_tick,
            game_time,
            ..Default::default()
        }
    }

    /// `setupAnimationStates`: sitting down, then the sitting pose.
    #[test]
    fn a_sitting_camel_plays_sit_down_then_the_pose() {
        let mut camel = camel_at(-100, 110);
        camel.tick(111, true, false);
        assert_eq!(camel.sit_start, Some(111));
        assert_eq!(camel.sit_pose_start, None);
        camel.game_time = 150;
        camel.tick(151, true, false);
        assert_eq!(camel.sit_start, None);
        assert_eq!(camel.sit_pose_start, Some(151));
    }

    #[test]
    fn standing_up_plays_until_the_transition_ends() {
        let mut camel = camel_at(100, 110);
        camel.tick(111, true, false);
        assert_eq!(camel.stand_up_start, Some(111));
        assert!(camel.refuse_to_move());
        camel.game_time = 100 + STANDUP_DURATION_TICKS;
        camel.tick(200, true, false);
        assert_eq!(camel.stand_up_start, None);
        assert!(!camel.refuse_to_move());
    }

    /// `onSyncedDataUpdated` arms the cooldown, and landing ends the dash
    /// once it has run down below 50.
    #[test]
    fn a_dash_ends_on_landing_after_its_cooldown_runs_down() {
        let mut camel = CamelSim::default();
        camel.set_dashing(true, false);
        assert_eq!(camel.jump_cooldown(), DASH_COOLDOWN_TICKS);
        camel.tick(1, true, false);
        assert_eq!(camel.dash_start, Some(1));
        for tick in 2..=7 {
            camel.tick(tick, true, false);
        }
        assert_eq!(camel.dash_start, None);
        assert_eq!(camel.jump_cooldown(), DASH_COOLDOWN_TICKS - 7);
    }

    #[test]
    fn the_first_synced_dash_arms_no_cooldown() {
        let mut camel = CamelSim::default();
        camel.set_dashing(true, true);
        assert_eq!(camel.jump_cooldown(), 0);
    }

    #[test]
    fn water_stands_a_sitting_camel_up() {
        let mut camel = camel_at(-100, 500);
        camel.set_pose(POSE_SITTING);
        camel.tick(1, false, true);
        assert!(!camel.is_sitting());
        assert!(!camel.pose_sitting());
    }

    #[test]
    fn it_walks_only_while_standing_and_not_dashing() {
        let mut camel = CamelSim::default();
        assert_eq!(camel.walk_target_speed(0.1), 0.6);
        camel.dash_start = Some(0);
        assert_eq!(camel.walk_target_speed(0.1), 0.0);
        camel.dash_start = None;
        camel.set_pose(POSE_SITTING);
        assert_eq!(camel.walk_target_speed(0.1), 0.0);
    }

    #[test]
    fn dimensions_follow_age_and_pose() {
        let adult = EntityDimensions::scalable(1.7, 2.375);
        let mut camel = CamelSim::default();
        assert_eq!(dimensions(&camel, false, adult), adult);
        assert_eq!(
            dimensions(&camel, true, adult),
            EntityDimensions::scalable(0.95, 1.4)
        );
        camel.set_pose(POSE_SITTING);
        assert_eq!(
            dimensions(&camel, false, adult),
            EntityDimensions::scalable(1.7, 2.375 - SITTING_HEIGHT_DIFFERENCE)
        );
        assert_eq!(
            dimensions(&camel, true, adult),
            EntityDimensions::scalable(0.95, 0.425)
        );
    }

    const STANDING_GAME_TIME: i64 = 200;

    use crate::entity::ridden::test_support::{pressing_forward, ride, saddled_mount, stone_floor};

    fn saddled_camel() -> LivingEntity {
        let mut camel = saddled_mount(EntityKind::Camel);
        camel.camel.game_time = STANDING_GAME_TIME;
        camel
    }

    #[test]
    fn a_camel_walks_the_way_its_rider_faces() {
        let floor = stone_floor();
        let mut camel = saddled_camel();
        camel.ridden.rider = pressing_forward();
        ride(&mut camel, &floor, 20);
        assert!(camel.position.z > 1.5, "z={}", camel.position.z);
        assert_eq!(camel.position.x, 0.5);
        assert!(camel.on_ground);
        assert_eq!(camel.position.y, 60.0);
    }

    #[test]
    fn its_head_follows_the_rider_and_its_pitch_is_halved() {
        let floor = stone_floor();
        let mut camel = saddled_camel();
        camel.ridden.rider = Rider {
            look: LookDirection::new(90.0, 40.0),
            ..Default::default()
        };
        ride(&mut camel, &floor, 1);
        assert_eq!(camel.look_dir, LookDirection::new(90.0, 20.0));
        assert_eq!(camel.body_y_rot_deg, 90.0);
        assert_eq!(camel.prev_look_dir.y_rot_deg(), 90.0);
    }

    #[test]
    fn a_sprinting_rider_speeds_it_up_unless_it_dashed() {
        let floor = stone_floor();
        let distance = |sprinting: bool, cooldown: bool| {
            let mut camel = saddled_camel();
            if cooldown {
                camel.camel.start_dash();
            }
            camel.ridden.rider = Rider {
                sprinting,
                ..pressing_forward()
            };
            ride(&mut camel, &floor, 15);
            camel.position.z
        };
        assert!(distance(true, false) > distance(false, false) * 1.5);
        assert_eq!(distance(true, true), distance(false, true));
    }

    #[test]
    fn a_charged_jump_dashes_forward_and_up_then_waits_out_the_cooldown() {
        let floor = stone_floor();
        let mut camel = saddled_camel();
        ride(&mut camel, &floor, 2);
        on_player_jump(&mut camel, 100);
        assert_eq!(camel.ridden.jump_pending_scale, 1.0);
        ride(&mut camel, &floor, 1);
        assert_eq!(camel.camel.jump_cooldown(), DASH_COOLDOWN_TICKS);
        assert!(camel.camel.dashing);
        assert!(camel.velocity.y > 0.4 && camel.position.y > 60.52);
        assert!(camel.position.z > 0.5 + 0.5);
        on_player_jump(&mut camel, 100);
        assert_eq!(camel.ridden.jump_pending_scale, 0.0);
    }

    #[test]
    fn an_unsaddled_or_airborne_camel_ignores_the_charge() {
        let floor = stone_floor();
        let mut camel = saddled_camel();
        camel.set_equipment(EquipmentSlot::Saddle, ItemStack::Empty);
        ride(&mut camel, &floor, 1);
        on_player_jump(&mut camel, 100);
        assert_eq!(camel.ridden.jump_pending_scale, 0.0);
        camel.set_equipment(EquipmentSlot::Saddle, ItemStack::new(ItemKind::Saddle, 1));
        camel.on_ground = false;
        on_player_jump(&mut camel, 100);
        assert_eq!(camel.ridden.jump_pending_scale, 0.0);
    }

    #[test]
    fn a_sitting_camel_stays_put_until_the_rider_pushes_forward() {
        let floor = stone_floor();
        let mut camel = saddled_camel();
        camel.camel.set_last_pose_change_tick(-100);
        camel.ridden.rider = Rider {
            strafe: 1.0,
            ..Default::default()
        };
        ride(&mut camel, &floor, 10);
        assert_eq!(camel.position.x, 0.5);
        assert!(camel.camel.is_sitting());
        camel.ridden.rider = pressing_forward();
        ride(&mut camel, &floor, 1);
        assert!(!camel.camel.is_sitting());
        assert!(camel.camel.is_in_pose_transition());
        ride(&mut camel, &floor, 10);
        assert_eq!(camel.position.z, 0.5);
    }

    #[test]
    fn it_steps_up_a_block_and_off_the_far_side() {
        let floor = stone_floor();
        let (store, table) = &floor;
        for x in -8..24 {
            store.set_block_state(x, 60, 3, table.find_state("stone", &[]), *table);
        }
        let mut camel = saddled_camel();
        camel.ridden.rider = pressing_forward();
        let mut highest = camel.position.y;
        for _ in 0..40 {
            ride(&mut camel, &floor, 1);
            highest = highest.max(camel.position.y);
        }
        assert_eq!(highest, 61.0);
        assert!(camel.position.z > 5.0 && camel.position.y == 60.0);
    }

    #[test]
    fn the_camel_floats_in_deep_water() {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 58, z, table.find_state("stone", &[]), table);
                for y in 59..63 {
                    store.set_block_state(x, y, z, table.find_state("water", &[]), table);
                }
            }
        }
        let mut camel = saddled_camel();
        camel.position = Position::new(0.5, 59.0, 0.5);
        ride(&mut camel, &(store, table), 80);
        assert!(camel.is_in_water);
        assert!(camel.position.y > 60.0, "y={}", camel.position.y);
    }

    fn lava_floor() -> (ChunkStore, BlockStateTable) {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 58, z, table.find_state("stone", &[]), table);
                for y in 59..64 {
                    store.set_block_state(x, y, z, table.find_state("lava", &[]), table);
                }
            }
        }
        (store, table)
    }

    fn wall_and_column(fill: &str, props: &[(&str, &str)]) -> (ChunkStore, BlockStateTable) {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        let state = table.find_state(fill, props);
        let wall = table.find_state("stone", &[]);
        for y in 60..72 {
            for z in 0..3 {
                store.set_block_state(0, y, z, state, table);
            }
            store.set_block_state(0, y, 3, wall, table);
        }
        (store, table)
    }

    #[test]
    fn a_camel_rises_against_a_ladder_it_pushes_into() {
        let world = wall_and_column("ladder", &[("facing", "north")]);
        let mut camel = saddled_camel();
        camel.ridden.rider = pressing_forward();
        ride(&mut camel, &world, 15);
        assert!(camel.position.y > 60.0, "y={}", camel.position.y);
    }

    #[test]
    fn a_camel_slides_down_a_ladder_slower_than_it_falls() {
        let ladder = wall_and_column("ladder", &[("facing", "north")]);
        let mut on_ladder = saddled_camel();
        on_ladder.position = Position::new(0.5, 68.0, 0.5);
        ride(&mut on_ladder, &ladder, 6);

        let air = (ChunkStore::with_origin_chunk(), BlockStateTable::native());
        let mut free = saddled_camel();
        free.position = Position::new(0.5, 68.0, 0.5);
        ride(&mut free, &air, 6);

        assert!(on_ladder.position.y > free.position.y);
    }

    #[test]
    fn pressing_into_a_ladder_underwater_rises() {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
            }
        }
        let ladder = table.find_state("ladder", &[("facing", "north")]);
        let water = table.find_state("water", &[]);
        for y in 60..72 {
            store.set_block_state(0, y, 0, ladder, table);
            store.set_block_state(0, y, 1, table.find_state("stone", &[]), table);
            store.set_block_state(-1, y, 0, water, table);
            store.set_block_state(1, y, 0, water, table);
        }
        let mut camel = saddled_camel();
        camel.position = Position::new(0.5, 62.0, 0.5);
        camel.ridden.rider = pressing_forward();
        ride(&mut camel, &(store, table), 10);
        assert!(camel.is_in_water);
        assert!(camel.position.y > 62.0, "y={}", camel.position.y);
    }

    #[test]
    fn powder_snow_never_lifts_a_camel() {
        let table = BlockStateTable::native();
        let store = ChunkStore::with_origin_chunk();
        for x in -8..24 {
            for z in -8..24 {
                store.set_block_state(x, 59, z, table.find_state("stone", &[]), table);
                store.set_block_state(x, 60, z, table.find_state("powder_snow", &[]), table);
            }
        }
        let mut camel = saddled_camel();
        camel.ridden.rider = pressing_forward();
        assert!(!camel.can_walk_on_powder_snow());
        ride(&mut camel, &(store, table), 10);
        assert!(camel.position.y <= 60.0, "y={}", camel.position.y);
    }

    #[test]
    fn lava_sinks_a_camel_gently() {
        let air = stone_floor();
        let mut falling = saddled_camel();
        falling.position = Position::new(0.5, 70.0, 0.5);
        ride(&mut falling, &air, 10);
        let air_sink = 70.0 - falling.position.y;

        let lava = lava_floor();
        let mut sunk = saddled_camel();
        sunk.position = Position::new(0.5, 62.0, 0.5);
        ride(&mut sunk, &lava, 10);
        assert!(sunk.ridden.lava_height > 0.0);
        assert!(
            62.0 - sunk.position.y < air_sink,
            "sank {}",
            62.0 - sunk.position.y
        );
    }

    #[test]
    fn a_camel_swims_through_lava_when_the_rider_pushes() {
        let lava = lava_floor();
        let mut camel = saddled_camel();
        camel.position = Position::new(0.5, 60.0, 0.5);
        camel.ridden.rider = pressing_forward();
        ride(&mut camel, &lava, 20);
        assert!(camel.ridden.lava_height > 0.0);
        assert!(camel.position.z > 0.5, "z={}", camel.position.z);
        assert_eq!(camel.position.x, 0.5);
    }

    fn sat_camel(game_time: i64, pose_tick: i64) -> CamelSim {
        camel_at(pose_tick, game_time)
    }

    #[test]
    fn riders_sit_on_the_hump_and_lower_with_a_sitting_camel() {
        let standing = camel_at(0, STANDING_GAME_TIME);
        let front = standing.passenger_attachment(0, 1, false, 2.375, 1.0, false, 0.0);
        assert!((front.y - 2.0).abs() < 1.0e-6 && (front.z - 0.5).abs() < 1.0e-6);
        let sitting = camel_at(-100, STANDING_GAME_TIME);
        let lowered = sitting.passenger_attachment(0, 1, false, 2.375 - 1.43, 1.0, false, 0.0);
        assert!((lowered.y - (2.375 - 1.43 - 0.375 + 0.2)).abs() < 1.0e-5);
    }

    #[test]
    fn a_second_rider_sits_behind_and_an_animal_a_little_forward() {
        let camel = camel_at(0, STANDING_GAME_TIME);
        let back = camel.passenger_attachment(1, 2, false, 2.375, 1.0, false, 0.0);
        assert!((back.z + 0.7).abs() < 1.0e-6);
        let animal = camel.passenger_attachment(1, 2, true, 2.375, 1.0, false, 0.0);
        assert!((animal.z + 0.5).abs() < 1.0e-6);
        let turned = camel.passenger_attachment(0, 1, false, 2.375, 1.0, false, 90.0);
        assert!((turned.x + 0.5).abs() < 1.0e-5 && turned.z.abs() < 1.0e-5);
    }

    #[test]
    fn the_seat_moves_with_the_pose_transition() {
        let camel = sat_camel(120, 100);
        let early = camel.body_anchor_y_offset(true, 0.0, 2.375, 1.0, false);
        let late = sat_camel(150, 100).body_anchor_y_offset(true, 0.0, 2.375, 1.0, false);
        assert!(early < 2.0 && late > early);
        assert!(
            (sat_camel(152, 100).body_anchor_y_offset(true, 0.0, 2.375, 1.0, false) - 2.0).abs()
                < 1.0e-5
        );
    }

    #[test]
    fn a_standing_camel_ties_its_lead_at_the_front_hump() {
        let camel = camel_at(0, STANDING_GAME_TIME);
        let offset = camel.leash_offset(0.0, 2.375, 1.7, false);
        let anchor = camel.body_anchor_y_offset(true, 0.0, 2.375, 1.0, false);
        assert_eq!(offset.y, anchor - f64::from(LEASH_ANCHOR_DROP));
        assert!((offset.y - (2.375 - 0.375 - 0.2)).abs() < 1.0e-6);
        assert_eq!(offset.x, 0.0);
        assert!((offset.z - f64::from(1.7_f32 * LEASH_FORWARD_FRACTION)).abs() < 1.0e-6);
    }

    #[test]
    fn a_sitting_camel_ties_its_lead_at_the_lowered_hump() {
        let camel = camel_at(-100, STANDING_GAME_TIME);
        let height = 2.375 - SITTING_HEIGHT_DIFFERENCE;
        let offset = camel.leash_offset(0.0, height, 1.7, false);
        let anchor = camel.body_anchor_y_offset(true, 0.0, height, 1.0, false);
        // The anchor sits at the body's base partway down, then the drop.
        assert!((anchor - (f64::from(height) - 0.375 + 0.2)).abs() < 1.0e-6);
        assert_eq!(offset.y, anchor - f64::from(LEASH_ANCHOR_DROP));
        assert!((offset.z - f64::from(1.7_f32 * LEASH_FORWARD_FRACTION)).abs() < 1.0e-6);
    }

    #[test]
    fn a_baby_camel_ties_its_lead_with_its_age_scale() {
        let camel = camel_at(0, STANDING_GAME_TIME);
        let offset = camel.leash_offset(0.0, 1.4, 0.95, true);
        let anchor = camel.body_anchor_y_offset(true, 0.0, 1.4, BABY_AGE_SCALE, true);
        assert_eq!(
            offset.y,
            anchor - f64::from(LEASH_ANCHOR_DROP * BABY_AGE_SCALE)
        );
        assert!((offset.y - (1.4 - 0.09375 - 0.2 * 0.6)).abs() < 1.0e-6);
        assert!((offset.z - f64::from(0.95_f32 * LEASH_FORWARD_FRACTION)).abs() < 1.0e-6);
    }

    #[test]
    fn a_leash_follows_the_front_anchor_through_a_pose_transition() {
        let partial = 0.5;
        let height = 2.375;
        let early = sat_camel(120, 100).leash_offset(partial, height, 1.7, false);
        let late = sat_camel(150, 100).leash_offset(partial, height, 1.7, false);
        let anchor = |camel: CamelSim| {
            camel.body_anchor_y_offset(true, partial, height, 1.0, false)
                - f64::from(LEASH_ANCHOR_DROP)
        };
        assert_eq!(early.y, anchor(sat_camel(120, 100)));
        assert_eq!(late.y, anchor(sat_camel(150, 100)));
        assert!(early.y < late.y);
    }
}
