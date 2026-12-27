//! Vanilla `HumanoidModel.setupAnim` for players: arm poses, the swing of
//! an attack or use, crouching, arm bob and swimming.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, FRAC_PI_6, PI};

use glam::{Vec2, Vec3};
use pomme_item::components::SwingAnimationType;

use super::spear::{self, SpearTiming};
use super::{BakedEntityModel, PartAnim, bake_model, bob_arm, head_rotation, lerp, vbox, vpart};
use crate::physics::movement::{mth_cos, mth_sin};

/// Vanilla `HumanoidModel.ArmPose`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ArmPose {
    #[default]
    Empty,
    Item,
    Block,
    BowAndArrow,
    ThrowTrident,
    CrossbowCharge,
    CrossbowHold,
    Spyglass,
    TootHorn,
    Brush,
    Spear,
}

impl ArmPose {
    pub fn is_two_handed(self) -> bool {
        matches!(
            self,
            Self::BowAndArrow | Self::CrossbowCharge | Self::CrossbowHold
        )
    }

    /// The poses a GUI preview shows.
    pub fn for_hand(held: bool, blocking: bool) -> Self {
        match (held, blocking) {
            (false, _) => Self::Empty,
            (true, true) => Self::Block,
            (true, false) => Self::Item,
        }
    }

    /// The arm of a player standing still, for the poses [`Self::for_hand`]
    /// gives. `head` is the head's pitch and yaw.
    pub fn still_arm(self, right: bool, head: Vec2) -> Vec3 {
        match self {
            Self::Item => Vec3::new(-PI / 10.0, 0.0, 0.0),
            Self::Block => blocking_arm(Vec3::ZERO, right, head),
            _ => Vec3::ZERO,
        }
    }

    fn affects_offhand_pose(self) -> bool {
        self.is_two_handed() || self == Self::ThrowTrident
    }
}

/// A use in progress: the arm using, its ticks, and what a kinetic weapon or
/// crossbow in it needs.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct UsingPose {
    pub right_arm: bool,
    pub ticks: f32,
    pub duration: i32,
    pub spear: Option<SpearTiming>,
    pub crossbow_charge_duration: f32,
}

/// The `AvatarRenderState` the arms read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AvatarPose {
    /// Right then left.
    pub arm_poses: [ArmPose; 2],
    pub main_right: bool,
    pub using: Option<UsingPose>,
    /// `swingAnimation`, and the swinging arm and type while one runs.
    pub swing: f32,
    pub swing_arm: Option<(bool, SwingAnimationType)>,
    /// The main hand's kinetic weapon.
    pub main_spear: Option<SpearTiming>,
    /// Ticks since a kinetic weapon last landed, partial tick included.
    pub ticks_since_hit: f32,
    pub swim_amount: f32,
    pub visually_swimming: bool,
    pub in_water: bool,
    pub auto_spin_attack: bool,
    pub fall_flying: bool,
    pub age: f32,
    /// Divides the walk swing: faster gliding stills the limbs.
    pub speed_value: f32,
}

struct Part {
    rot: Vec3,
    offset: Vec3,
}

#[derive(Clone, Copy)]
pub struct WalkPose {
    pub head_x_rot_deg: f32,
    pub head_y_rot_deg: f32,
    pub walk_pos: f32,
    pub walk_speed: f32,
    pub crouching: bool,
    pub passenger: bool,
}

struct Humanoid {
    head: Part,
    body: Part,
    right_arm: Part,
    left_arm: Part,
    right_leg: Part,
    left_leg: Part,
}

impl Humanoid {
    fn arm(&mut self, right: bool) -> &mut Part {
        if right {
            &mut self.right_arm
        } else {
            &mut self.left_arm
        }
    }

    fn parts(self) -> [(&'static str, Part); 6] {
        [
            ("head", self.head),
            ("body", self.body),
            ("right_arm", self.right_arm),
            ("left_arm", self.left_arm),
            ("right_leg", self.right_leg),
            ("left_leg", self.left_leg),
        ]
    }
}

pub fn compute_avatar_anim(
    model: &BakedEntityModel,
    walk: WalkPose,
    pose: &AvatarPose,
) -> PartAnim {
    let part = |rot: Vec3| Part {
        rot,
        offset: Vec3::ZERO,
    };
    let mut head = head_rotation(walk.head_x_rot_deg, walk.head_y_rot_deg);
    if pose.fall_flying {
        head.x = -FRAC_PI_4;
    }
    let speed = pose.speed_value.max(1.0);
    let phase = walk.walk_pos * 0.6662;
    let arm_swing = |phase: f32| mth_cos(phase) * walk.walk_speed / speed;
    let leg_swing = |phase: f32| mth_cos(phase) * 1.4 * walk.walk_speed / speed;
    let mut m = Humanoid {
        head: part(head),
        body: part(Vec3::ZERO),
        right_arm: part(Vec3::new(arm_swing(phase + PI), 0.0, 0.0)),
        left_arm: part(Vec3::new(arm_swing(phase), 0.0, 0.0)),
        right_leg: part(Vec3::new(leg_swing(phase), 0.005, 0.005)),
        left_leg: part(Vec3::new(leg_swing(phase + PI), -0.005, -0.005)),
    };
    if walk.passenger {
        m.right_arm.rot.x -= PI / 5.0;
        m.left_arm.rot.x -= PI / 5.0;
        m.right_leg.rot = Vec3::new(-1.4137167, PI / 10.0, 0.07853982);
        m.left_leg.rot = Vec3::new(-1.4137167, -PI / 10.0, -0.07853982);
    }

    // The used hand's arm is posed first, else the offhand's unless its pose
    // takes both.
    let first = match pose.using {
        Some(using) => using.right_arm,
        None => {
            let offhand_right = !pose.main_right;
            if arm_pose(pose, offhand_right).is_two_handed() {
                pose.main_right
            } else {
                offhand_right
            }
        }
    };
    pose_arm(&mut m, pose, first, walk.crouching);
    if !arm_pose(pose, first).affects_offhand_pose() {
        pose_arm(&mut m, pose, !first, walk.crouching);
    }

    attack(&mut m, pose);
    if walk.crouching {
        m.body.rot.x = 0.5;
        m.right_arm.rot.x += 0.4;
        m.left_arm.rot.x += 0.4;
        m.right_leg.offset.z += 4.0;
        m.left_leg.offset.z += 4.0;
        m.head.offset.y += 4.2;
        m.body.offset.y += 3.2;
        m.left_arm.offset.y += 3.2;
        m.right_arm.offset.y += 3.2;
    }
    for (right, side) in [(true, 1.0), (false, -1.0)] {
        if arm_pose(pose, right) != ArmPose::Spyglass {
            let (x, z) = bob_arm(pose.age, side);
            m.arm(right).rot.x += x;
            m.arm(right).rot.z += z;
        }
    }
    if pose.swim_amount > 0.0 {
        swim(&mut m, pose, walk.walk_pos);
    }

    let mut anim = PartAnim::default();
    for (name, part) in m.parts() {
        if let Some(i) = model.parts.iter().position(|p| p.name == name) {
            anim.rotation.push((i, part.rot));
            if part.offset != Vec3::ZERO {
                anim.translation.push((i, part.offset));
            }
        }
    }
    anim
}

fn arm_pose(pose: &AvatarPose, right: bool) -> ArmPose {
    pose.arm_poses[usize::from(!right)]
}

/// Vanilla `poseRightArm` / `poseLeftArm`.
fn pose_arm(m: &mut Humanoid, pose: &AvatarPose, right: bool, crouching: bool) {
    let head = m.head.rot;
    let side = if right { 1.0 } else { -1.0 };
    let using = pose.using.filter(|using| using.right_arm == right);
    let arm = m.arm(right).rot;
    let posed = match arm_pose(pose, right) {
        ArmPose::Empty => Vec3::new(arm.x, 0.0, arm.z),
        ArmPose::Item => Vec3::new(arm.x * 0.5 - PI / 10.0, 0.0, arm.z),
        ArmPose::Block => blocking_arm(arm, right, head.truncate()),
        ArmPose::BowAndArrow => {
            let other = m.arm(!right);
            other.rot.x = -FRAC_PI_2 + head.x;
            other.rot.y = head.y + 0.5 * side;
            Vec3::new(-FRAC_PI_2 + head.x, -0.1 * side + head.y, arm.z)
        }
        ArmPose::ThrowTrident => Vec3::new(arm.x * 0.5 - PI, 0.0, arm.z),
        ArmPose::CrossbowCharge => {
            let held = Vec3::new(-0.97079635, -0.8 * side, arm.z);
            let (ticks, duration) =
                using.map_or((0.0, 1.0), |u| (u.ticks, u.crossbow_charge_duration));
            let alpha = ticks.clamp(0.0, duration) / duration.max(1.0);
            let pulling = m.arm(!right);
            pulling.rot.y = lerp(alpha, 0.4, 0.85) * side;
            pulling.rot.x = lerp(alpha, held.x, -FRAC_PI_2);
            held
        }
        ArmPose::CrossbowHold => {
            let shooting = m.arm(!right);
            shooting.rot.y = 0.6 * side + head.y;
            shooting.rot.x = -1.5 + head.x;
            Vec3::new(-FRAC_PI_2 + head.x + 0.1, -0.3 * side + head.y, arm.z)
        }
        ArmPose::Spyglass => {
            let crouch = if crouching { PI / 12.0 } else { 0.0 };
            Vec3::new(
                (head.x - 1.9198622 - crouch).clamp(-2.4, 3.3),
                head.y - PI / 12.0 * side,
                arm.z,
            )
        }
        ArmPose::TootHorn => Vec3::new(
            head.x.clamp(-1.2, 1.2) - 1.4835298,
            head.y - FRAC_PI_6 * side,
            arm.z,
        ),
        ArmPose::Brush => Vec3::new(arm.x * 0.5 - PI / 5.0, 0.0, arm.z),
        ArmPose::Spear => spear::third_person_arm(
            arm,
            head,
            right,
            pose.fall_flying || pose.swim_amount > 0.0,
            using.and_then(|u| Some((u.spear?, u.ticks))),
        ),
    };
    m.arm(right).rot = posed;
}

fn blocking_arm(arm: Vec3, right: bool, head: Vec2) -> Vec3 {
    Vec3::new(
        arm.x * 0.5 - 0.9424779 + head.x.clamp(-1.3962634, 0.43633232),
        if right { -30.0f32 } else { 30.0 }.to_radians() + head.y.clamp(-FRAC_PI_6, FRAC_PI_6),
        arm.z,
    )
}

/// Vanilla `setupAttackAnimation`.
fn attack(m: &mut Humanoid, pose: &AvatarPose) {
    let a = pose.swing;
    let Some((right, kind)) = pose.swing_arm.filter(|_| a > 0.0) else {
        return;
    };
    let side = if right { 1.0 } else { -1.0 };
    let twist = mth_sin(a.sqrt() * PI * 2.0) * 0.2 * side;
    m.body.rot.y = twist;
    // The shoulders, 5 units either side of the middle, follow the body.
    let (sin, cos) = (mth_sin(twist) * 5.0, mth_cos(twist) * 5.0);
    m.right_arm.offset += Vec3::new(5.0 - cos, 0.0, sin);
    m.left_arm.offset += Vec3::new(cos - 5.0, 0.0, -sin);
    m.right_arm.rot.y += twist;
    m.left_arm.rot.y += twist;
    m.left_arm.rot.x += twist;
    let head_x = m.head.rot.x;
    match kind {
        SwingAnimationType::None => {}
        SwingAnimationType::Whack => {
            let aa = mth_sin(spear::out_quart(a) * PI);
            let bb = mth_sin(a * PI) * -(head_x - 0.7) * 0.75;
            let arm = m.arm(right);
            arm.rot.x -= aa * 1.2 + bb;
            arm.rot.y += twist * 2.0;
            arm.rot.z += mth_sin(a * PI) * -0.4;
        }
        SwingAnimationType::Stab => {
            m.right_arm.rot.y -= twist;
            m.left_arm.rot.y -= twist;
            m.left_arm.rot.x -= twist;
            m.arm(right).rot.x += spear::third_person_attack_pitch(a);
        }
    }
}

/// Vanilla `setupSwimAnimation`.
fn swim(m: &mut Humanoid, pose: &AvatarPose, walk_pos: f32) {
    let amount = pose.swim_amount;
    if !pose.fall_flying {
        m.head.rot.x = rot_lerp(amount, m.head.rot.x, -FRAC_PI_4);
    }

    let swim_pos = walk_pos % 26.0;
    if pose.using.is_none() {
        let quadratic = |x: f32| -65.0 * x + x * x;
        for right in [false, true] {
            let swinging = pose.swing_arm.is_some_and(|(arm, _)| arm == right);
            let amount = if arm_pose(pose, right) != ArmPose::Spear && !swinging {
                amount
            } else {
                0.0
            };
            let side = if right { 1.0 } else { -1.0 };
            let target = if swim_pos < 14.0 {
                let roll = 1.8707964 * quadratic(swim_pos) / quadratic(14.0);
                Vec3::new(0.0, PI, PI - side * roll)
            } else if swim_pos < 22.0 {
                let t = (swim_pos - 14.0) / 8.0;
                let roll = if right {
                    1.2707963 + 1.8707964 * t
                } else {
                    5.012389 - 1.8707964 * t
                };
                Vec3::new(FRAC_PI_2 * t, PI, roll)
            } else {
                let t = (swim_pos - 22.0) / 4.0;
                Vec3::new(FRAC_PI_2 - FRAC_PI_2 * t, PI, PI)
            };
            // Vanilla wraps the left arm's angles to the short way round, not
            // the right's.
            let step = if right { lerp } else { rot_lerp };
            let rot = &mut m.arm(right).rot;
            *rot = Vec3::new(
                step(amount, rot.x, target.x),
                step(amount, rot.y, target.y),
                step(amount, rot.z, target.z),
            );
        }
    }

    let kick = walk_pos * 0.33333334;
    m.left_leg.rot.x = lerp(amount, m.left_leg.rot.x, 0.3 * mth_cos(kick + PI));
    m.right_leg.rot.x = lerp(amount, m.right_leg.rot.x, 0.3 * mth_cos(kick));
}

/// `Mth.rotLerpRad`.
fn rot_lerp(t: f32, from: f32, to: f32) -> f32 {
    let diff = (to - from + PI).rem_euclid(PI * 2.0) - PI;
    from + t * diff
}

/// Vanilla `SpinAttackEffectModel.createLayer`, 64x64: two boxes, the second
/// twice the size and higher up.
pub fn bake_spin_attack_model() -> BakedEntityModel {
    let boxes = (0..2).map(|i| {
        let y = -16.0 - 3.2 + 9.6 * (i + 1) as f32;
        vpart(
            &format!("box{i}"),
            None,
            Vec3::ZERO,
            vec![vbox((0, 0), (-8.0, y, -8.0), (16.0, 32.0, 16.0))],
        )
    });
    let mut model = bake_model(boxes.collect(), 64, 64);
    model.part_scales = vec![0.75, 1.5];
    model
}

/// Vanilla `SpinAttackEffectModel.setupAnim`.
pub fn compute_spin_attack_anim(model: &BakedEntityModel, age: f32) -> PartAnim {
    let mut anim = PartAnim::default();
    for i in 0..model.parts.len() {
        let degrees = age * -((45 + (i + 1) * 5) as f32);
        let yaw = (degrees + 180.0).rem_euclid(360.0) - 180.0;
        anim.rotation
            .push((i, Vec3::new(0.0, yaw.to_radians(), 0.0)));
    }
    anim
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_spin_boxes_turn_at_different_speeds() {
        let model = bake_spin_attack_model();
        assert_eq!(model.part_scales, [0.75, 1.5]);
        let anim = compute_spin_attack_anim(&model, 1.0);
        assert_eq!(anim.rotation[0].1.y, (-50.0f32).to_radians());
        assert_eq!(anim.rotation[1].1.y, (-55.0f32).to_radians());
    }

    #[test]
    fn a_drawn_bow_brings_the_off_arm_across() {
        for (right, expected) in [(true, [-0.1, 0.5]), (false, [-0.5, 0.1])] {
            let pose = AvatarPose {
                arm_poses: if right {
                    [ArmPose::BowAndArrow, ArmPose::Empty]
                } else {
                    [ArmPose::Empty, ArmPose::BowAndArrow]
                },
                main_right: right,
                ..AvatarPose::default()
            };
            let part = |rot| Part {
                rot,
                offset: Vec3::ZERO,
            };
            let mut m = Humanoid {
                head: part(Vec3::ZERO),
                body: part(Vec3::ZERO),
                right_arm: part(Vec3::ZERO),
                left_arm: part(Vec3::ZERO),
                right_leg: part(Vec3::ZERO),
                left_leg: part(Vec3::ZERO),
            };
            pose_arm(&mut m, &pose, right, false);
            let yaws = [m.right_arm.rot.y, m.left_arm.rot.y];
            assert!(
                yaws.iter()
                    .zip(expected)
                    .all(|(yaw, e)| (yaw - e).abs() < 1e-6)
            );
        }
    }
}
