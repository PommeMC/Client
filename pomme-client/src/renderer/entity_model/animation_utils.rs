//! Vanilla `AnimationUtils`' arm poses, shared by the models that hold
//! weapons, and the armed render state they read.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::PI;

use super::{ModelPose, bob_arm};
use crate::physics::movement::{mth_cos, mth_sin};

/// `CrossbowItem.getChargeDuration` without Quick Charge: 1.25 s.
// TODO: `EnchantmentHelper.modifyCrossbowChargingTime` (Quick Charge
// shortens it).
const CROSSBOW_CHARGE_DURATION: f32 = 25.0;

/// The arm pose a renderer picks, and the `ArmedEntityRenderState` fields
/// its model reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ArmedAnims<P> {
    pub arm_pose: P,
    /// `mainArm == HumanoidArm.LEFT`.
    pub left_handed: bool,
    /// `ticksUsingItem`.
    pub ticks_using_item: f32,
}

/// A model's right and left arm parts.
#[derive(Clone, Copy)]
pub(super) struct Arms {
    pub right: usize,
    pub left: usize,
}

impl Arms {
    pub fn get(self, right: bool) -> usize {
        if right { self.right } else { self.left }
    }
}

/// Vanilla `AnimationUtils.bobArms`.
pub(super) fn bob_arms(m: &mut ModelPose, arms: Arms, age_in_ticks: f32) {
    for (arm, side) in [(arms.right, 1.0), (arms.left, -1.0)] {
        let (x, z) = bob_arm(age_in_ticks, side);
        m.rot[arm].x += x;
        m.rot[arm].z += z;
    }
}

/// Vanilla `AnimationUtils.swingWeaponDown`.
pub(super) fn swing_weapon_down(
    m: &mut ModelPose,
    arms: Arms,
    main_right: bool,
    attack_time: f32,
    age_in_ticks: f32,
) {
    let attack2 = mth_sin(attack_time * PI);
    let attack = mth_sin((1.0 - (1.0 - attack_time) * (1.0 - attack_time)) * PI);
    m.rot[arms.right].z = 0.0;
    m.rot[arms.left].z = 0.0;
    m.rot[arms.right].y = 0.15707964;
    m.rot[arms.left].y = -0.15707964;
    let (main, off) = (arms.get(main_right), arms.get(!main_right));
    m.rot[main].x = -1.8849558 + mth_cos(age_in_ticks * 0.09) * 0.15;
    m.rot[off].x = -0.0 + mth_cos(age_in_ticks * 0.19) * 0.5;
    m.rot[main].x += attack2 * 2.2 - attack * 0.4;
    m.rot[off].x += attack2 * 1.2 - attack * 0.4;
    bob_arms(m, arms, age_in_ticks);
}

/// Vanilla `AnimationUtils.animateCrossbowHold`.
pub(super) fn animate_crossbow_hold(
    m: &mut ModelPose,
    arms: Arms,
    head: usize,
    holding_in_right_arm: bool,
) {
    let head = m.rot[head];
    let sign = if holding_in_right_arm { 1.0 } else { -1.0 };
    let holding = &mut m.rot[arms.get(holding_in_right_arm)];
    holding.y = -0.3 * sign + head.y;
    holding.x = -1.5707964 + head.x + 0.1;
    let shooting = &mut m.rot[arms.get(!holding_in_right_arm)];
    shooting.y = 0.6 * sign + head.y;
    shooting.x = -1.5 + head.x;
}

/// Vanilla `AnimationUtils.animateCrossbowCharge`.
pub(super) fn animate_crossbow_charge(
    m: &mut ModelPose,
    arms: Arms,
    ticks_using_item: f32,
    holding_in_right_arm: bool,
) {
    let sign = if holding_in_right_arm { 1.0 } else { -1.0 };
    let holding = &mut m.rot[arms.get(holding_in_right_arm)];
    holding.y = -0.8 * sign;
    holding.x = -0.97079635;
    let use_ticks = ticks_using_item.clamp(0.0, CROSSBOW_CHARGE_DURATION);
    let lerp_alpha = use_ticks / CROSSBOW_CHARGE_DURATION;
    let pulling = &mut m.rot[arms.get(!holding_in_right_arm)];
    pulling.y = super::lerp(lerp_alpha, 0.4, 0.85) * sign;
    pulling.x = super::lerp(lerp_alpha, -0.97079635, -1.5707964);
}
