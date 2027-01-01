//! Vanilla `SpearAnimations`: a kinetic weapon's charge and stab, on the
//! arm, the held item and the first-person view.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::{FRAC_PI_2, PI};

use glam::{Mat4, Quat, Vec3};
use pomme_item::components::{KineticWeapon, KineticWeaponCondition};

use crate::physics::movement::mth_sin;

/// The fields of a `KineticWeapon` its animation reads.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpearTiming {
    delay_ticks: i32,
    dismount_ticks: i32,
    knockback_ticks: i32,
    damage_ticks: i32,
    forward_movement: f32,
}

impl SpearTiming {
    pub fn new(weapon: &KineticWeapon) -> Self {
        let ticks = |condition: Option<KineticWeaponCondition>| {
            condition.map_or(0, |c| c.max_duration_ticks)
        };
        Self {
            delay_ticks: weapon.delay_ticks,
            dismount_ticks: ticks(weapon.dismount_conditions),
            knockback_ticks: ticks(weapon.knockback_conditions),
            damage_ticks: ticks(weapon.damage_conditions),
            forward_movement: weapon.forward_movement,
        }
    }
}

struct UseParams {
    raise: f32,
    raise_start: f32,
    raise_middle: f32,
    raise_end: f32,
    sway: f32,
    lower: f32,
    raise_back: f32,
    sway_intensity: f32,
    sway_slow: f32,
    sway_fast: f32,
}

impl UseParams {
    fn new(weapon: SpearTiming, time: f32) -> Self {
        let raised = weapon.delay_ticks;
        let swayed = weapon.dismount_ticks + raised;
        let lowered = weapon.knockback_ticks + raised;
        let raised_back = weapon.damage_ticks + raised;
        let span = |start: i32, end: i32| progress(time, start as f32, end as f32);
        let raise = span(0, raised);
        let sway = span(swayed - 20, swayed);
        let lower = out_cubic(in_out_elastic(progress(
            time - 20.0,
            (lowered - 40) as f32,
            lowered as f32,
        )));
        let raise_back = span(raised_back - 5, raised_back);
        let sway_intensity = 2.0 * out_circ(sway) - 2.0 * in_circ(raise_back);
        Self {
            raise,
            raise_start: progress(raise, 0.0, 0.5),
            raise_middle: progress(raise, 0.5, 0.8),
            raise_end: progress(raise, 0.8, 1.0),
            sway,
            lower,
            raise_back,
            sway_intensity,
            sway_slow: mth_sin(time * 19.0 * (PI / 180.0)) * sway_intensity,
            sway_fast: mth_sin(time * 30.0 * (PI / 180.0)) * sway_intensity,
        }
    }
}

/// `thirdPersonHandUse`: the spear arm's rotation. `using` is the weapon and
/// the ticks it has been in use.
pub fn third_person_arm(
    arm: Vec3,
    head: Vec3,
    right_arm: bool,
    low: bool,
    using: Option<(SpearTiming, f32)>,
) -> Vec3 {
    let invert = if right_arm { 1.0 } else { -1.0 };
    let mut yaw = -0.1 * invert + head.y;
    let mut pitch = -FRAC_PI_2 + head.x + 0.8;
    if low {
        pitch -= 0.9599311;
    }
    yaw = yaw.to_degrees().clamp(-60.0, 60.0).to_radians();
    pitch = pitch.to_degrees().clamp(-120.0, 30.0).to_radians();
    let mut roll = arm.z;
    if let Some((weapon, ticks)) = using
        && ticks > 0.0
    {
        let p = UseParams::new(weapon, ticks);
        yaw += -invert * p.sway_fast * (PI / 180.0) * p.sway_intensity;
        roll += -invert * p.sway_slow * (PI / 180.0) * p.sway_intensity * 0.5;
        pitch += (PI / 180.0)
            * (-40.0 * p.raise_start + 30.0 * p.raise_middle - 20.0 * p.raise_end
                + 20.0 * p.lower
                + 10.0 * p.raise_back
                + 0.6 * p.sway_slow * p.sway_intensity);
    }
    Vec3::new(pitch, yaw, roll)
}

/// The arm's extra pitch during a stab (`thirdPersonAttackHand`).
pub fn third_person_attack_pitch(attack: f32) -> f32 {
    let (prepare, stab, retract) = stab_phases(attack);
    (90.0 * prepare - 120.0 * stab + 30.0 * retract) * (PI / 180.0)
}

fn stab_phases(attack: f32) -> (f32, f32, f32) {
    (
        in_out_sine(progress(attack, 0.0, 0.05)),
        in_quad(progress(attack, 0.05, 0.2)),
        in_out_expo(progress(attack, 0.4, 1.0)),
    )
}

/// `thirdPersonUseItem`: the held spear's transform while it's charged.
pub fn third_person_use_item(
    weapon: SpearTiming,
    ticks: f32,
    attack: f32,
    ticks_since_hit: f32,
    right_arm: bool,
) -> Mat4 {
    if ticks == 0.0 {
        return Mat4::IDENTITY;
    }
    let (_, stab, retract) = stab_phases(attack);
    let p = UseParams::new(weapon, ticks);
    let invert = if right_arm { 1.0 } else { -1.0 };
    let raise = 1.0 - out_back(1.0 - p.raise);
    let feedback = hit_feedback(ticks_since_hit);
    Mat4::from_translation(Vec3::new(
        0.0,
        -feedback * 0.4,
        -weapon.forward_movement * (raise - p.raise_back) + feedback,
    )) * around(
        Quat::from_rotation_x(
            -(70.0 * (p.raise - p.raise_back) - 40.0 * (stab - retract)).to_radians(),
        ),
        Vec3::new(0.0, -0.03125, 0.125),
    ) * around(
        Quat::from_rotation_y(
            (invert * 90.0 * (p.raise - p.sway + 3.0 * retract + stab)).to_radians(),
        ),
        Vec3::new(0.0, 0.0, 0.125),
    )
}

/// `thirdPersonAttackItem`: the main hand's item during a stab.
pub fn third_person_attack_item(weapon: Option<SpearTiming>, attack: f32) -> Mat4 {
    if attack <= 0.0 {
        return Mat4::IDENTITY;
    }
    let forward = weapon.map_or(0.0, |w| w.forward_movement);
    let (_, stab, retract) = stab_phases(attack);
    around(
        Quat::from_rotation_x(-(70.0 * (stab - retract)).to_radians()),
        Vec3::new(0.0, -0.125, 0.125),
    ) * Mat4::from_translation(Vec3::new(0.0, forward * (stab - retract), 0.0))
}

/// `firstPersonUse`: the charge, applied to the item's view transform.
pub fn first_person_use(
    weapon: SpearTiming,
    ticks: f32,
    ticks_since_hit: f32,
    invert: f32,
) -> Mat4 {
    let p = UseParams::new(weapon, ticks);
    Mat4::from_translation(Vec3::new(
        invert * (p.raise * 0.15 + p.raise_end * -0.05 + p.sway * -0.1 + p.sway_slow * 0.005),
        p.raise * -0.075 + p.raise_middle * 0.075 + p.sway_fast * 0.01,
        p.raise_start * 0.05 + p.raise_end * -0.05 + p.sway_slow * 0.005,
    )) * around(
        Quat::from_rotation_x(
            (-65.0 * in_out_back(p.raise) - 35.0 * p.lower + 100.0 * p.raise_back
                - 0.5 * p.sway_fast)
                .to_radians(),
        ),
        Vec3::new(0.0, 0.1, 0.0),
    ) * around(
        Quat::from_rotation_y(
            -(invert * (-90.0 * progress(p.raise, 0.5, 0.55) + 90.0 * p.sway + 2.0 * p.sway_slow))
                .to_radians(),
        ),
        Vec3::new(invert * 0.15, 0.0, 0.0),
    ) * Mat4::from_translation(Vec3::new(0.0, -hit_feedback(ticks_since_hit), 0.0))
}

/// `firstPersonAttack`: a stab.
pub fn first_person_attack(attack: f32, invert: f32) -> Mat4 {
    let start = in_out_sine(progress(attack, 0.0, 0.05));
    let middle = out_back(progress(attack, 0.05, 0.2));
    let end = in_out_expo(progress(attack, 0.4, 1.0));
    Mat4::from_translation(Vec3::new(
        invert * 0.1 * (start - middle),
        -0.075 * (start - end),
        0.65 * (start - middle),
    )) * Mat4::from_rotation_x(-(70.0 * (start - end)).to_radians())
        * Mat4::from_translation(Vec3::new(0.0, 0.0, -0.25 * (end - middle)))
}

/// `PoseStack.rotateAround`.
fn around(rotation: Quat, pivot: Vec3) -> Mat4 {
    Mat4::from_translation(pivot) * Mat4::from_quat(rotation) * Mat4::from_translation(-pivot)
}

/// `hitFeedbackAmount`.
fn hit_feedback(ticks: f32) -> f32 {
    0.4 * (out_quart(progress(ticks, 1.0, 3.0)) - in_out_sine(progress(ticks, 3.0, 10.0)))
}

/// Where `time` is from `start` to `end`, clamped to 0..1.
fn progress(time: f32, start: f32, end: f32) -> f32 {
    ((time - start) / (end - start)).clamp(0.0, 1.0)
}

fn in_quad(x: f32) -> f32 {
    x * x
}

fn out_cubic(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(3)
}

pub fn out_quart(x: f32) -> f32 {
    1.0 - (1.0 - x).powi(4)
}

fn in_out_sine(x: f32) -> f32 {
    -((PI * x).cos() - 1.0) / 2.0
}

fn in_circ(x: f32) -> f32 {
    1.0 - (1.0 - x * x).sqrt()
}

fn out_circ(x: f32) -> f32 {
    (1.0 - (x - 1.0) * (x - 1.0)).sqrt()
}

fn out_back(x: f32) -> f32 {
    1.0 + 2.70158 * (x - 1.0).powi(3) + 1.70158 * (x - 1.0).powi(2)
}

fn in_out_back(x: f32) -> f32 {
    if x < 0.5 {
        4.0 * x * x * (7.189819 * x - 2.5949094) / 2.0
    } else {
        let t = 2.0 * x - 2.0;
        (t * t * (3.5949094 * t + 2.5949094) + 2.0) / 2.0
    }
}

fn in_out_expo(x: f32) -> f32 {
    if x == 0.0 || x == 1.0 {
        x
    } else if x < 0.5 {
        2f32.powf(20.0 * x - 10.0) / 2.0
    } else {
        (2.0 - 2f32.powf(-20.0 * x + 10.0)) / 2.0
    }
}

fn in_out_elastic(x: f32) -> f32 {
    if x == 0.0 || x == 1.0 {
        return x;
    }
    let sin = ((20.0 * x - 11.125) * PI * 4.0 / 9.0).sin();
    if x < 0.5 {
        -(2f32.powf(20.0 * x - 10.0) * sin) / 2.0
    } else {
        2f32.powf(-20.0 * x + 10.0) * sin / 2.0 + 1.0
    }
}
