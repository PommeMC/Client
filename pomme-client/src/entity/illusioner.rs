//! The client half of vanilla `Illusioner`: the mirror images an invisible
//! one shows in its body's place.

use glam::DVec3;

use super::HURT_DURATION;

/// `clientSideIllusionTicks` and `clientSideIllusionOffsets`: the images'
/// last and next offsets, and the ticks left moving between them.
#[derive(Clone, Copy, Default)]
pub struct IllusionerSim {
    ticks: i32,
    offsets: [[DVec3; 4]; 2],
}

impl IllusionerSim {
    /// `aiStep`'s client side for an invisible illusioner `tick_count` ticks
    /// old: when it's just been hurt, and once a minute, the images scatter
    /// afresh, which it returns true for; as the hurt ends they gather back.
    pub fn tick(&mut self, tick_count: u32, hurt_time: u8) -> bool {
        self.ticks = (self.ticks - 1).max(0);
        if hurt_time == 1 || tick_count.is_multiple_of(1200) {
            self.ticks = 3;
            for i in 0..4 {
                self.offsets[0][i] = self.offsets[1][i];
                self.offsets[1][i] = DVec3::new(
                    (-6.0 + fastrand::i32(0..13) as f64) * 0.5,
                    f64::from((fastrand::i32(0..6) - 4).max(0)),
                    (-6.0 + fastrand::i32(0..13) as f64) * 0.5,
                );
            }
            return true;
        }
        if hurt_time == HURT_DURATION - 1 {
            self.ticks = 3;
            self.offsets[0] = self.offsets[1];
            self.offsets[1] = [DVec3::ZERO; 4];
        }
        false
    }

    /// `getIllusionOffsets`: each image's offset, eased from the last to the
    /// next while they move.
    pub fn offsets(&self, partial: f32) -> [DVec3; 4] {
        if self.ticks <= 0 {
            return self.offsets[1];
        }
        let scale = f64::from((self.ticks as f32 - partial) / 3.0).powf(0.25);
        std::array::from_fn(|i| self.offsets[1][i] * (1.0 - scale) + self.offsets[0][i] * scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A hit gathers the images back as the hurt starts, then scatters them
    /// within 3 blocks across and 1 up as it ends, each move easing over
    /// three ticks.
    #[test]
    fn a_hit_gathers_then_scatters_the_images() {
        let mut sim = IllusionerSim::default();
        assert!(!sim.tick(1, HURT_DURATION - 1));
        assert_eq!(sim.offsets(0.0), [DVec3::ZERO; 4]);
        assert!(sim.tick(2, 1));
        for _ in 0..3 {
            sim.tick(3, 0);
        }
        let scattered = sim.offsets(0.0);
        assert!(
            scattered
                .iter()
                .all(|o| o.x.abs() <= 3.0 && o.z.abs() <= 3.0)
        );
        assert!(scattered.iter().all(|o| (0.0..=1.0).contains(&o.y)));
        sim.tick(4, HURT_DURATION - 1);
        assert_eq!(sim.offsets(0.0), scattered);
        for _ in 0..3 {
            sim.tick(5, 0);
        }
        assert_eq!(sim.offsets(0.0), [DVec3::ZERO; 4]);
    }

    /// Once a minute the images move even unhurt.
    #[test]
    fn the_images_move_once_a_minute() {
        let mut sim = IllusionerSim::default();
        assert!(sim.tick(1200, 0));
        assert!(!sim.tick(1201, 0));
    }
}
