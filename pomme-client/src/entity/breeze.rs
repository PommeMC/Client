//! The client half of vanilla `Breeze`: the `AnimationState`s its synced
//! pose and `tick` start, and the particles and whirl sound that tick makes.

/// `Pose.LONG_JUMPING`'s id.
const POSE_LONG_JUMPING: u32 = 6;
/// `Pose.SLIDING`'s id.
const POSE_SLIDING: u32 = 15;
/// `Pose.SHOOTING`'s id.
const POSE_SHOOTING: u32 = 16;
/// `Pose.INHALING`'s id.
const POSE_INHALING: u32 = 17;
/// `Pose.STANDING`'s id.
const POSE_STANDING: u32 = 0;

/// `JUMP_TRAIL_DURATION_TICKS`.
const JUMP_TRAIL_DURATION_TICKS: u32 = 5;
/// `SLIDE_PARTICLES_AMOUNT`.
pub const SLIDE_PARTICLES_AMOUNT: u32 = 20;
/// `IDLE_PARTICLES_AMOUNT`.
pub const IDLE_PARTICLES_AMOUNT: u32 = 1;
/// `JUMP_TRAIL_PARTICLES_AMOUNT`.
pub const JUMP_TRAIL_PARTICLES_AMOUNT: u32 = 3;
/// `WHIRL_SOUND_FREQUENCY_MAX`.
const WHIRL_SOUND_FREQUENCY_MAX: u32 = 80;
/// `Mob.getAmbientSoundInterval`.
const AMBIENT_SOUND_INTERVAL: i32 = 80;
/// The bound of `Mob.baseTick`'s ambient roll.
const AMBIENT_ROLL_BOUND: i32 = 1000;

/// What a tick asks the app to spawn or play.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreezeTick {
    /// `emitGroundParticles`' amount, 0 for none.
    pub ground_particles: u32,
    /// `emitJumpTrailParticles` fired this tick.
    pub jump_trail: bool,
    /// `playWhirlSound`.
    pub whirl: bool,
}

/// `Breeze`'s client state. Start ticks are the breeze's `tickCount` when
/// each `AnimationState` started, `None` while stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BreezeSim {
    pose: u32,
    idle_start: Option<u32>,
    shoot_start: Option<u32>,
    slide_start: Option<u32>,
    slide_back_start: Option<u32>,
    inhale_start: Option<u32>,
    long_jump_start: Option<u32>,
    jump_trail_started_tick: u32,
    sound_tick: u32,
    ambient_sound_time: i32,
}

/// `AnimationState.startIfStopped`.
fn start_if_stopped(state: &mut Option<u32>, tick_count: u32) {
    state.get_or_insert(tick_count);
}

impl BreezeSim {
    /// `onSyncedDataUpdated(DATA_POSE)` at `tick_count`, called for every
    /// pose value received, repeats included.
    pub fn set_pose(&mut self, pose: u32, tick_count: u32) {
        self.pose = pose;
        self.shoot_start = None;
        self.idle_start = None;
        self.inhale_start = None;
        self.long_jump_start = None;
        match pose {
            POSE_SHOOTING => start_if_stopped(&mut self.shoot_start, tick_count),
            POSE_INHALING => start_if_stopped(&mut self.inhale_start, tick_count),
            POSE_SLIDING => start_if_stopped(&mut self.slide_start, tick_count),
            _ => {}
        }
    }

    /// `tick` up to `super.tick()`, at the `tickCount` it runs with.
    pub fn tick(&mut self, tick_count: u32) -> BreezeTick {
        let mut out = BreezeTick::default();
        match self.pose {
            POSE_SHOOTING | POSE_INHALING | POSE_STANDING => {
                self.jump_trail_started_tick = 0;
                out.ground_particles = IDLE_PARTICLES_AMOUNT;
            }
            POSE_SLIDING => out.ground_particles = SLIDE_PARTICLES_AMOUNT,
            POSE_LONG_JUMPING => {
                start_if_stopped(&mut self.long_jump_start, tick_count);
                self.jump_trail_started_tick += 1;
                out.jump_trail = self.jump_trail_started_tick <= JUMP_TRAIL_DURATION_TICKS;
            }
            _ => {}
        }
        start_if_stopped(&mut self.idle_start, tick_count);
        if self.pose != POSE_SLIDING && self.slide_start.is_some() {
            self.slide_back_start = Some(tick_count);
            self.slide_start = None;
        }
        self.sound_tick = if self.sound_tick == 0 {
            fastrand::u32(1..=WHIRL_SOUND_FREQUENCY_MAX)
        } else {
            self.sound_tick - 1
        };
        out.whirl = self.sound_tick == 0;
        out
    }

    /// `Mob.baseTick`'s ambient roll, run after `tick`: whether
    /// `playAmbientSound` fires. `Breeze` plays it locally, so the client
    /// rolls it itself; its `getTarget` is empty here, so it always plays.
    pub fn ambient(&mut self, alive: bool) -> bool {
        let roll = alive && fastrand::i32(0..AMBIENT_ROLL_BOUND) < self.ambient_sound_time;
        self.ambient_sound_time = if roll {
            -AMBIENT_SOUND_INTERVAL
        } else {
            self.ambient_sound_time + 1
        };
        roll
    }

    /// `idle`'s start tick.
    pub fn idle_start(&self) -> Option<u32> {
        self.idle_start
    }

    /// `shoot`'s start tick.
    pub fn shoot_start(&self) -> Option<u32> {
        self.shoot_start
    }

    /// `slide`'s start tick.
    pub fn slide_start(&self) -> Option<u32> {
        self.slide_start
    }

    /// `slideBack`'s start tick.
    pub fn slide_back_start(&self) -> Option<u32> {
        self.slide_back_start
    }

    /// `inhale`'s start tick.
    pub fn inhale_start(&self) -> Option<u32> {
        self.inhale_start
    }

    /// `longJump`'s start tick.
    pub fn long_jump_start(&self) -> Option<u32> {
        self.long_jump_start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Shooting and inhaling swap their clocks in and out, and the idle
    /// loop restarts after each pose.
    #[test]
    fn poses_start_and_reset_their_clocks() {
        let mut sim = BreezeSim::default();
        sim.tick(1);
        assert_eq!(sim.idle_start(), Some(1));
        sim.set_pose(POSE_SHOOTING, 5);
        assert_eq!((sim.shoot_start(), sim.idle_start()), (Some(5), None));
        sim.tick(5);
        assert_eq!(sim.idle_start(), Some(5));
        sim.set_pose(POSE_INHALING, 9);
        assert_eq!((sim.shoot_start(), sim.inhale_start()), (None, Some(9)));
        sim.set_pose(POSE_STANDING, 12);
        assert_eq!(sim.inhale_start(), None);
    }

    /// Leaving a slide starts the slide-back and stops the slide; the slide
    /// survives the other poses' resets.
    #[test]
    fn leaving_a_slide_plays_the_slide_back() {
        let mut sim = BreezeSim::default();
        sim.set_pose(POSE_SLIDING, 3);
        sim.tick(4);
        assert_eq!(sim.slide_start(), Some(3));
        assert_eq!(sim.tick(5).ground_particles, SLIDE_PARTICLES_AMOUNT);
        sim.set_pose(POSE_STANDING, 6);
        assert_eq!(sim.slide_start(), Some(3));
        sim.tick(6);
        assert_eq!((sim.slide_start(), sim.slide_back_start()), (None, Some(6)));
    }

    /// A long jump trails block particles for five ticks, and the trail
    /// restarts once the breeze stands again.
    #[test]
    fn the_jump_trail_lasts_five_ticks() {
        let mut sim = BreezeSim::default();
        sim.set_pose(POSE_LONG_JUMPING, 0);
        let trail: Vec<bool> = (1..=7).map(|t| sim.tick(t).jump_trail).collect();
        assert_eq!(trail, [true, true, true, true, true, false, false]);
        assert_eq!(sim.long_jump_start(), Some(1));
        sim.set_pose(POSE_STANDING, 8);
        assert_eq!(sim.tick(8).ground_particles, IDLE_PARTICLES_AMOUNT);
        sim.set_pose(POSE_LONG_JUMPING, 9);
        assert!(sim.tick(9).jump_trail);
    }

    /// The idle sound rolls more likely each tick, and waits out its
    /// interval after sounding; a dead breeze makes none.
    #[test]
    fn the_idle_sound_waits_out_its_interval() {
        let mut sim = BreezeSim::default();
        let idles: Vec<u32> = (1..=2000).filter(|_| sim.ambient(true)).collect();
        assert!(idles.len() >= 2);
        assert!(
            idles
                .windows(2)
                .all(|w| w[1] - w[0] >= AMBIENT_SOUND_INTERVAL as u32)
        );
        assert!(!BreezeSim::default().ambient(false));
    }

    /// The whirl sounds once every 1 to 80 ticks.
    #[test]
    fn the_whirl_sounds_within_eighty_ticks() {
        let mut sim = BreezeSim::default();
        let whirls: Vec<u32> = (1..=400).filter(|&t| sim.tick(t).whirl).collect();
        assert!(whirls.len() >= 400 / (WHIRL_SOUND_FREQUENCY_MAX as usize + 1));
        assert!(
            whirls
                .windows(2)
                .all(|w| w[1] - w[0] <= WHIRL_SOUND_FREQUENCY_MAX + 1)
        );
    }
}
