//! The client half of vanilla `Camel`: the synced dash flag and pose tick,
//! the dash cooldown, and the five `AnimationState` clocks
//! `setupAnimationStates` drives.

use super::POSE_SITTING;
use super::dimensions::EntityDimensions;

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
/// `Camel.SITTING_HEIGHT_DIFFERENCE`.
const SITTING_HEIGHT_DIFFERENCE: f32 = 1.43;
/// `Camel.BABY_STANDING_DIMENSIONS`.
const BABY_STANDING_DIMENSIONS: (f32, f32) = (0.95, 1.4);
/// `Camel.BABY_SITTING_DIMENSIONS`.
const BABY_SITTING_DIMENSIONS: (f32, f32) = (0.95, 0.425);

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
    /// `DASH` (data 18); `onSyncedDataUpdated` arms the cooldown unless it
    /// is the first tick.
    pub fn set_dashing(&mut self, dashing: bool, first_tick: bool) {
        self.dashing = dashing;
        if !first_tick && self.dash_cooldown == 0 {
            self.dash_cooldown = DASH_COOLDOWN_TICKS;
        }
    }

    /// `LAST_POSE_CHANGE_TICK` (data 19).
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
    fn is_in_pose_transition(&self) -> bool {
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
    use super::*;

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
}
