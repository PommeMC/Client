//! The client half of vanilla `Frog`: the `AnimationState`s its synced poses
//! and its swimming start.

/// `Pose.LONG_JUMPING`'s id.
const POSE_LONG_JUMPING: u32 = 6;
/// `Pose.CROAKING`'s id.
const POSE_CROAKING: u32 = 8;
/// `Pose.USING_TONGUE`'s id.
const POSE_USING_TONGUE: u32 = 9;

/// Start ticks are the frog's `tickCount` when each `AnimationState` started,
/// `None` while stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct FrogSim {
    pub jump_start: Option<u32>,
    pub croak_start: Option<u32>,
    pub tongue_start: Option<u32>,
    pub swim_idle_start: Option<u32>,
}

impl FrogSim {
    /// `Frog.onSyncedDataUpdated(DATA_POSE)`: each state starts on its pose,
    /// again on a repeat, and stops on any other.
    pub fn set_pose(&mut self, pose: u32, tick_count: u32) {
        let state = |on: u32| (pose == on).then_some(tick_count);
        self.jump_start = state(POSE_LONG_JUMPING);
        self.croak_start = state(POSE_CROAKING);
        self.tongue_start = state(POSE_USING_TONGUE);
    }

    /// `Frog.tick`'s `swimIdleAnimationState.animateWhen`.
    pub fn tick(&mut self, in_water: bool, moving: bool, tick_count: u32) {
        if in_water && !moving {
            self.swim_idle_start.get_or_insert(tick_count);
        } else {
            self.swim_idle_start = None;
        }
    }

    /// `jumpAnimationState.isStarted`, which holds `updateWalkAnimation` at 0.
    pub fn is_jumping(&self) -> bool {
        self.jump_start.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_pose_starts_its_state_and_any_other_stops_it() {
        let mut frog = FrogSim::default();
        frog.set_pose(POSE_LONG_JUMPING, 10);
        assert_eq!(frog.jump_start, Some(10));
        assert!(frog.is_jumping());
        frog.set_pose(POSE_LONG_JUMPING, 14);
        assert_eq!(frog.jump_start, Some(14));
        frog.set_pose(POSE_CROAKING, 20);
        assert_eq!((frog.jump_start, frog.croak_start), (None, Some(20)));
        frog.set_pose(POSE_USING_TONGUE, 30);
        assert_eq!((frog.croak_start, frog.tongue_start), (None, Some(30)));
        frog.set_pose(0, 40);
        assert_eq!(frog, FrogSim::default());
    }

    #[test]
    fn swim_idle_runs_while_still_in_water() {
        let mut frog = FrogSim::default();
        frog.tick(true, false, 5);
        frog.tick(true, false, 6);
        assert_eq!(frog.swim_idle_start, Some(5));
        frog.tick(true, true, 7);
        assert_eq!(frog.swim_idle_start, None);
        frog.tick(true, false, 8);
        frog.tick(false, false, 9);
        assert_eq!(frog.swim_idle_start, None);
    }
}
