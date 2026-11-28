//! Vanilla `ElytraAnimationState`: the angles a worn elytra's wings ease
//! toward each tick, spread while gliding, tucked while crouching.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4};

use glam::{DVec3, FloatExt, Vec3};

const REST: Vec3 = Vec3::new(0.2617994, 0.0, -0.2617994);
const CROUCHING: Vec3 = Vec3::new(0.6981317, 0.08726646, -FRAC_PI_4);

/// The left wing's x, y and z rotations, this tick's and last tick's.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ElytraAnimationState {
    rot: Vec3,
    prev_rot: Vec3,
}

impl ElytraAnimationState {
    /// `movement` is the wearer's velocity.
    pub fn tick(&mut self, fall_flying: bool, crouching: bool, movement: DVec3) {
        self.prev_rot = self.rot;
        let target = if fall_flying {
            let mut ratio = 1.0;
            if movement.y < 0.0 {
                ratio = 1.0 - ((-normalize(movement).y).powf(1.5) as f32);
            }
            Vec3::new(
                REST.x.lerp(0.34906584, ratio),
                0.0,
                REST.z.lerp(-FRAC_PI_2, ratio),
            )
        } else if crouching {
            CROUCHING
        } else {
            REST
        };
        self.rot += (target - self.rot) * 0.3;
    }

    /// The angles at `partial_tick` between last tick's and this tick's.
    pub fn rot(&self, partial_tick: f32) -> Vec3 {
        // `Mth.lerp` on each angle.
        self.prev_rot + (self.rot - self.prev_rot) * partial_tick
    }
}

/// `Vec3.normalize`, which gives zero for a vector under 1e-5 long.
fn normalize(v: DVec3) -> DVec3 {
    let length = v.length();
    if length < f64::from(1.0e-5_f32) {
        DVec3::ZERO
    } else {
        v / length
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn settled(fall_flying: bool, crouching: bool, movement: DVec3) -> Vec3 {
        let mut state = ElytraAnimationState::default();
        for _ in 0..100 {
            state.tick(fall_flying, crouching, movement);
        }
        state.rot(1.0)
    }

    #[test]
    fn the_wings_ease_from_zero_toward_their_pose() {
        let mut state = ElytraAnimationState::default();
        state.tick(false, false, DVec3::ZERO);
        assert_eq!(state.rot(0.0), Vec3::ZERO);
        assert_eq!(state.rot(1.0), REST * 0.3);
        assert!(
            (settled(false, true, DVec3::ZERO) - CROUCHING)
                .abs()
                .max_element()
                < 1e-6
        );
    }

    #[test]
    fn a_level_glide_spreads_the_wings_and_a_dive_folds_them() {
        let level = settled(true, false, DVec3::new(0.0, 0.0, 1.0));
        assert!(
            (level - Vec3::new(0.34906584, 0.0, -FRAC_PI_2))
                .abs()
                .max_element()
                < 1e-6
        );
        // Straight down: `pow(1, 1.5)` leaves the wings at rest.
        let dive = settled(true, false, DVec3::new(0.0, -1.0, 0.0));
        assert!((dive - REST).abs().max_element() < 1e-6);
    }
}
