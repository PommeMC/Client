//! The client half of vanilla `Ravager`: the stun and roar countdowns and the
//! roar's knockback.

use glam::DVec3;

use crate::physics::aabb::Aabb;

/// The stun (`Ravager.handleEntityEvent`).
pub const EVENT_STUNNED: i8 = 39;
/// The roar's particles and knockback (`Ravager.handleEntityEvent`).
pub const EVENT_ROAR: i8 = 69;

/// `Ravager.STUN_DURATION`.
const STUN_DURATION: u8 = 40;
/// The roar countdown a stun hands over to.
pub const ROAR_DURATION: u8 = 20;
const ROAR_REACH: f64 = 4.0;
const ROAR_KNOCKBACK: f64 = 4.0;
const ROAR_LIFT: f64 = 0.2;
/// `addRoarParticleEffects`' POOF count.
pub const ROAR_PARTICLES: usize = 40;
pub const ROAR_PARTICLE_SPREAD: f64 = 0.2;

/// `Ravager.stunnedTick` and `roarTick`.
#[derive(Clone, Copy, Default)]
pub struct RavagerSim {
    stunned_ticks: u8,
    roar_ticks: u8,
}

impl RavagerSim {
    pub fn stunned_ticks(&self) -> u8 {
        self.stunned_ticks
    }

    /// `Ravager.handleEntityEvent(39)`.
    pub fn stun(&mut self) {
        self.stunned_ticks = STUN_DURATION;
    }

    /// The roar and stun countdowns of `Ravager.aiStep`: the stun hands over
    /// to the roar when it ends.
    pub fn tick(&mut self) {
        self.roar_ticks = self.roar_ticks.saturating_sub(1);
        if self.stunned_ticks > 0 {
            self.stunned_ticks -= 1;
            if self.stunned_ticks == 0 {
                self.roar_ticks = ROAR_DURATION;
            }
        }
    }

    /// `RavagerRenderer.extractRenderState`'s roar animation.
    pub fn roar_animation(&self, partial_tick: f32) -> f32 {
        if self.roar_ticks > 0 {
            (f32::from(ROAR_DURATION) - f32::from(self.roar_ticks) + partial_tick)
                / f32::from(ROAR_DURATION)
        } else {
            0.0
        }
    }
}

/// `Ravager.applyRoarKnockbackClient` for one target: `strongKnockback` when
/// it's in reach of the ravager's roar.
pub fn roar_knockback(
    ravager_pos: DVec3,
    ravager_box: Aabb,
    target_pos: DVec3,
    target_box: &Aabb,
) -> Option<DVec3> {
    ravager_box
        .inflate(DVec3::splat(ROAR_REACH))
        .intersects(target_box)
        .then(|| strong_knockback(ravager_pos, target_pos))
}

/// `Ravager.strongKnockback`.
fn strong_knockback(ravager_pos: DVec3, target_pos: DVec3) -> DVec3 {
    let xd = target_pos.x - ravager_pos.x;
    let zd = target_pos.z - ravager_pos.z;
    let dd = (xd * xd + zd * zd).max(0.001);
    DVec3::new(
        xd / dd * ROAR_KNOCKBACK,
        ROAR_LIFT,
        zd / dd * ROAR_KNOCKBACK,
    )
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::EntityKind;

    use super::*;
    use crate::entity::dimensions::EntityDimensions;

    /// A stun that runs out hands over to a 20-tick roar, whose animation
    /// then runs from 0 toward 1.
    #[test]
    fn a_stun_ends_in_a_roar() {
        let mut sim = RavagerSim::default();
        sim.stun();
        for _ in 0..STUN_DURATION - 1 {
            sim.tick();
        }
        assert_eq!((sim.stunned_ticks(), sim.roar_ticks), (1, 0));
        sim.tick();
        assert_eq!((sim.stunned_ticks(), sim.roar_ticks), (0, ROAR_DURATION));
        assert_eq!(sim.roar_animation(0.0), 0.0);
        sim.tick();
        assert_eq!(sim.roar_ticks, ROAR_DURATION - 1);
        assert!((sim.roar_animation(0.0) - 0.05).abs() < 1e-6);
    }

    /// The roar throws a target within 4 blocks of the ravager's box away
    /// from it, and leaves a farther one alone.
    #[test]
    fn the_roar_throws_the_near_away() {
        let ravager = DVec3::ZERO;
        let hull = |kind, pos| EntityDimensions::of(kind).make_bounding_box(pos);
        let ravager_box = hull(EntityKind::Ravager, ravager);
        let near = DVec3::new(2.0, 0.0, 0.0);
        let kick = roar_knockback(ravager, ravager_box, near, &hull(EntityKind::Player, near))
            .expect("in reach");
        assert_eq!(kick, DVec3::new(4.0 / 2.0, 0.2, 0.0));
        let far = DVec3::new(8.0, 0.0, 0.0);
        assert_eq!(
            roar_knockback(ravager, ravager_box, far, &hull(EntityKind::Player, far)),
            None
        );
    }
}
