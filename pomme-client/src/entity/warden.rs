//! The client half of vanilla `Warden`: the tendril and heart counters, the
//! heartbeat, and the `AnimationState`s its entity events and poses start.

/// `AngerLevel.ANGRY.getMinimumAnger()`.
const ANGRY_MIN_ANGER: i32 = 80;

/// `Pose.EMERGING`'s id, which a warden spawned with data 1 takes.
pub const POSE_EMERGING: u32 = 13;

/// The `Pose` ids (`Pose.id`) whose arrival starts a warden animation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WardenPose {
    /// `ROARING`, 11.
    Roaring,
    /// `SNIFFING`, 12.
    Sniffing,
    /// `EMERGING`, 13.
    Emerging,
    /// `DIGGING`, 14.
    Digging,
}

impl WardenPose {
    /// The warden pose with wire id `id`, `None` for every other pose.
    pub fn from_id(id: i32) -> Option<Self> {
        match id {
            11 => Some(Self::Roaring),
            12 => Some(Self::Sniffing),
            13 => Some(Self::Emerging),
            14 => Some(Self::Digging),
            _ => None,
        }
    }
}

/// `Warden`'s client state. Start ticks are the warden's `tickCount` when
/// each `AnimationState` started, `None` while stopped.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct WardenSim {
    /// `CLIENT_ANGER_LEVEL`.
    pub anger: i32,
    tendril: i32,
    prev_tendril: i32,
    heart: i32,
    prev_heart: i32,
    roar_start: Option<u32>,
    sniff_start: Option<u32>,
    emerge_start: Option<u32>,
    digging_start: Option<u32>,
    attack_start: Option<u32>,
    sonic_boom_start: Option<u32>,
}

impl WardenSim {
    /// `getHeartBeatDelay`: 40 ticks calm, down to 10 once angry.
    fn heartbeat_delay(&self) -> u32 {
        let anger = self.anger as f32 / ANGRY_MIN_ANGER as f32;
        (40 - (anger.clamp(0.0, 1.0) * 30.0).floor() as i32) as u32
    }

    /// The client side of `tick` at vanilla's post-increment `tickCount`:
    /// returns whether the heart beats this tick, which plays
    /// `entity.warden.heartbeat` unless the warden is silent.
    // TODO: `clientDiggingParticles` while emerging or digging (no block
    // particle yet).
    pub fn tick(&mut self, tick_count: u32) -> bool {
        let beat = tick_count.is_multiple_of(self.heartbeat_delay());
        if beat {
            self.heart = 10;
        }
        self.prev_tendril = self.tendril;
        if self.tendril > 0 {
            self.tendril -= 1;
        }
        self.prev_heart = self.heart;
        if self.heart > 0 {
            self.heart -= 1;
        }
        beat
    }

    /// `handleEntityEvent` at `tick_count`: 4 swaps the roar for the attack,
    /// 61 twitches the tendrils, 62 starts the sonic boom. Returns false for
    /// ids the warden leaves to `LivingEntity`.
    pub fn handle_entity_event(&mut self, id: u8, tick_count: u32) -> bool {
        match id {
            4 => {
                self.roar_start = None;
                self.attack_start = Some(tick_count);
            }
            61 => self.tendril = 10,
            62 => self.sonic_boom_start = Some(tick_count),
            _ => return false,
        }
        true
    }

    /// `onSyncedDataUpdated(DATA_POSE)` at `tick_count`, called for every
    /// pose value received, repeats included: a warden pose (re)starts its
    /// animation.
    pub fn set_pose(&mut self, pose_id: i32, tick_count: u32) {
        let start = Some(tick_count);
        match WardenPose::from_id(pose_id) {
            Some(WardenPose::Roaring) => self.roar_start = start,
            Some(WardenPose::Sniffing) => self.sniff_start = start,
            Some(WardenPose::Emerging) => self.emerge_start = start,
            Some(WardenPose::Digging) => self.digging_start = start,
            None => {}
        }
    }

    /// `getTendrilAnimation`.
    pub fn tendril_animation(&self, partial: f32) -> f32 {
        crate::renderer::entity_model::lerp(partial, self.prev_tendril as f32, self.tendril as f32)
            / 10.0
    }

    /// `getHeartAnimation`.
    pub fn heart_animation(&self, partial: f32) -> f32 {
        crate::renderer::entity_model::lerp(partial, self.prev_heart as f32, self.heart as f32)
            / 10.0
    }

    /// `roarAnimationState`'s start tick.
    pub fn roar_start(&self) -> Option<u32> {
        self.roar_start
    }

    /// `sniffAnimationState`'s start tick.
    pub fn sniff_start(&self) -> Option<u32> {
        self.sniff_start
    }

    /// `emergeAnimationState`'s start tick.
    pub fn emerge_start(&self) -> Option<u32> {
        self.emerge_start
    }

    /// `diggingAnimationState`'s start tick.
    pub fn digging_start(&self) -> Option<u32> {
        self.digging_start
    }

    /// `attackAnimationState`'s start tick.
    pub fn attack_start(&self) -> Option<u32> {
        self.attack_start
    }

    /// `sonicBoomAnimationState`'s start tick.
    pub fn sonic_boom_start(&self) -> Option<u32> {
        self.sonic_boom_start
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Calm, the heart beats every 40 ticks; at `ANGRY` anger and above,
    /// every 10. Each beat fades the heart from 1 over ten ticks.
    #[test]
    fn heartbeat_speeds_up_with_anger() {
        let mut sim = WardenSim::default();
        assert!(sim.tick(40));
        assert_eq!(sim.heart_animation(0.0), 1.0);
        assert_eq!(sim.heart_animation(1.0), 0.9);
        assert!(!sim.tick(41));
        assert!(!sim.tick(50));
        for t in 51..60 {
            sim.tick(t);
        }
        assert_eq!(sim.heart_animation(1.0), 0.0);
        sim.anger = 40;
        assert_eq!(sim.heartbeat_delay(), 25);
        sim.anger = 150;
        assert_eq!(sim.heartbeat_delay(), 10);
        assert!(sim.tick(60));
    }

    /// Event 61 raises the tendrils to full, fading over ten ticks.
    #[test]
    fn tendril_event_fades_over_ten_ticks() {
        let mut sim = WardenSim::default();
        assert!(sim.handle_entity_event(61, 5));
        assert_eq!(sim.tendril_animation(1.0), 1.0);
        sim.tick(1);
        assert_eq!(sim.tendril_animation(0.0), 1.0);
        assert_eq!(sim.tendril_animation(1.0), 0.9);
        for t in 2..11 {
            sim.tick(t);
        }
        assert_eq!(sim.tendril_animation(1.0), 0.0);
    }

    /// The attack cancels a roar; the sonic boom and poses start their own
    /// clocks; other events and poses fall through.
    #[test]
    fn events_and_poses_start_animations() {
        let mut sim = WardenSim::default();
        sim.set_pose(11, 3);
        assert_eq!(sim.roar_start(), Some(3));
        assert!(sim.handle_entity_event(4, 7));
        assert_eq!((sim.roar_start(), sim.attack_start()), (None, Some(7)));
        assert!(sim.handle_entity_event(62, 8));
        assert_eq!(sim.sonic_boom_start(), Some(8));
        assert!(!sim.handle_entity_event(3, 9));
        sim.set_pose(12, 10);
        sim.set_pose(13, 11);
        sim.set_pose(14, 12);
        sim.set_pose(0, 13);
        assert_eq!(sim.sniff_start(), Some(10));
        assert_eq!(sim.emerge_start(), Some(11));
        assert_eq!(sim.digging_start(), Some(12));
    }
}
