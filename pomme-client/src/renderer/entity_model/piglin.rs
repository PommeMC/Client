//! Piglin, piglin brute and zombified piglin: `AdultPiglinModel`,
//! `BabyPiglinModel` and the armour `PiglinModel.createArmorMeshSet` bakes,
//! posed by `HumanoidModel.setupAnim` with `AbstractPiglinModel`'s ears and
//! `PiglinModel`'s or `ZombifiedPiglinModel`'s arms.

// Vanilla's radian literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use std::f32::consts::PI;

use glam::Vec3;

use super::{
    BakedEntityModel, EntityPart, HumanoidArmorSlot, ModelPose, PartAnim, bake_model, bob_arm,
    deformed, find_part, humanoid_armor_parts, inflate, rotated, vbox, vpart, zombie_arms,
};
use crate::physics::movement::{mth_cos, mth_sin};

/// `AbstractPiglinModel.ADULT_EAR_ANGLE_IN_DEGREES` and
/// `BABY_EAR_ANGLE_IN_DEGREES`.
const ADULT_EAR_ANGLE_IN_DEGREES: f32 = 30.0;
const BABY_EAR_ANGLE_IN_DEGREES: f32 = 5.0;

/// `CrossbowItem.getChargeDuration` without Quick Charge: 1.25 s.
// TODO: `EnchantmentHelper.modifyCrossbowChargingTime` (Quick Charge
// shortens it).
const CROSSBOW_CHARGE_DURATION: f32 = 25.0;

/// A player-mesh limb: the base box and its 0.25-inflated overlay (sleeve or
/// pants), which vanilla hangs off the limb as a cubeless child.
fn limb(name: &str, offset: Vec3, origin_x: f32, origin_y: f32, uv: [(i32, i32); 2]) -> EntityPart {
    let cube = |uv| vbox(uv, (origin_x, origin_y, -2.0), (4.0, 12.0, 4.0));
    vpart(
        name,
        None,
        offset,
        vec![cube(uv[0]), deformed(cube(uv[1]), 0.25)],
    )
}

/// Vanilla `AdultPiglinModel.createBodyLayer`: `PlayerModel.createMesh` with
/// wide arms, its body and head replaced (`AbstractPiglinModel.addHead`) and
/// the hat cleared; the jacket, sleeves and pants stay.
pub fn bake_piglin_model() -> BakedEntityModel {
    let body = |uv| vbox(uv, (-4.0, 0.0, -2.0), (8.0, 12.0, 4.0));
    let parts = vec![
        vpart(
            "head",
            None,
            Vec3::ZERO,
            vec![
                vbox((0, 0), (-5.0, -8.0, -4.0), (10.0, 8.0, 8.0)),
                vbox((31, 1), (-2.0, -4.0, -5.0), (4.0, 4.0, 1.0)),
                vbox((2, 4), (2.0, -2.0, -5.0), (1.0, 2.0, 1.0)),
                vbox((2, 0), (-3.0, -2.0, -5.0), (1.0, 2.0, 1.0)),
            ],
        ),
        rotated(
            vpart(
                "left_ear",
                Some(0),
                Vec3::new(4.5, -6.0, 0.0),
                vec![vbox((51, 6), (0.0, 0.0, -2.0), (1.0, 5.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, -0.5235988),
        ),
        rotated(
            vpart(
                "right_ear",
                Some(0),
                Vec3::new(-4.5, -6.0, 0.0),
                vec![vbox((39, 6), (-1.0, 0.0, -2.0), (1.0, 5.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, 0.5235988),
        ),
        vpart(
            "body",
            None,
            Vec3::ZERO,
            vec![body((16, 16)), deformed(body((16, 32)), 0.25)],
        ),
        limb(
            "right_arm",
            Vec3::new(-5.0, 2.0, 0.0),
            -3.0,
            -2.0,
            [(40, 16), (40, 32)],
        ),
        limb(
            "left_arm",
            Vec3::new(5.0, 2.0, 0.0),
            -1.0,
            -2.0,
            [(32, 48), (48, 48)],
        ),
        limb(
            "right_leg",
            Vec3::new(-1.9, 12.0, 0.0),
            -2.0,
            0.0,
            [(0, 16), (0, 32)],
        ),
        limb(
            "left_leg",
            Vec3::new(1.9, 12.0, 0.0),
            -2.0,
            0.0,
            [(16, 48), (0, 48)],
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `BabyPiglinModel.createBodyLayer`: its own 64x64 mesh, the ears
/// tilted on cubeless pivots the animation turns. The cubeless hat is left
/// out.
pub fn bake_baby_piglin_model() -> BakedEntityModel {
    let ear = |name: &str, side: f32, uv| {
        [
            vpart(name, Some(1), Vec3::new(side * 4.2, -4.0, 0.0), vec![]),
            rotated(
                vpart(
                    &format!("{name}_r1"),
                    None,
                    Vec3::new(side, 1.75, 0.0),
                    vec![vbox(uv, (-0.5, -3.0, -2.0), (1.0, 6.0, 4.0))],
                ),
                Vec3::new(0.0, 0.0, -side * 0.6109),
            ),
        ]
    };
    let arm = |name: &str, x: f32, uv| {
        vpart(
            name,
            None,
            Vec3::new(x, 15.0, 0.0),
            vec![vbox(uv, (-1.0, 0.0, -1.5), (2.0, 5.0, 3.0))],
        )
    };
    let leg = |name: &str, x: f32, uv| {
        vpart(
            name,
            None,
            Vec3::new(x, 20.0, 0.0),
            vec![vbox(uv, (-1.5, 0.0, -1.5), (3.0, 4.0, 3.0))],
        )
    };
    let [left_ear, mut left_ear_r1] = ear("left_ear", 1.0, (0, 21));
    let [right_ear, mut right_ear_r1] = ear("right_ear", -1.0, (18, 13));
    left_ear_r1.parent = Some(2);
    right_ear_r1.parent = Some(4);
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 18.0, -0.5),
            vec![vbox((0, 13), (-3.0, -3.0, -1.0), (6.0, 5.0, 3.0))],
        ),
        vpart(
            "head",
            None,
            Vec3::new(0.0, 15.0, 0.0),
            vec![
                vbox((21, 30), (-1.5, -3.0, -4.5), (3.0, 3.0, 1.0)),
                vbox((0, 0), (-4.5, -6.0, -3.5), (9.0, 6.0, 7.0)),
            ],
        ),
        left_ear,
        left_ear_r1,
        right_ear,
        right_ear_r1,
        arm("left_arm", 4.0, (28, 13)),
        arm("right_arm", -4.0, (10, 30)),
        leg("right_leg", -1.5, (22, 23)),
        leg("left_leg", 1.5, (10, 23)),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `PiglinModel.createArmorMeshSet(INNER_ARMOR_DEFORMATION,
/// new CubeDeformation(1.02f))` (`LayerDefinitions`): the humanoid armour
/// mesh, its outer layer 0.02 thicker. The ears it empties have no cubes.
pub fn bake_piglin_armor_model(slot: HumanoidArmorSlot) -> BakedEntityModel {
    let mut parts = humanoid_armor_parts(slot);
    if slot != HumanoidArmorSlot::Legs {
        inflate(&mut parts, 0.02);
    }
    bake_model(parts, 64, 32)
}

/// Vanilla `PiglinArmPose`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PiglinArmPose {
    AttackingWithMeleeWeapon,
    CrossbowHold,
    CrossbowCharge,
    AdmiringItem,
    Dancing,
    #[default]
    Default,
}

/// What `PiglinRenderer.extractRenderState` adds to the render state, and
/// the `ArmedEntityRenderState` fields the piglin models read.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PiglinAnims {
    /// `PiglinRenderState.armPose`; always `Default` for the zombified
    /// piglin.
    pub arm_pose: PiglinArmPose,
    /// `mainArm == HumanoidArm.LEFT`.
    pub left_handed: bool,
    /// `ticksUsingItem`.
    pub ticks_using_item: f32,
}

/// A piglin family `HumanoidRenderState`.
pub struct PiglinState {
    pub head_x_rot_deg: f32,
    pub local_head_y_rot_deg: f32,
    pub walk_pos: f32,
    pub walk_speed: f32,
    /// `HumanoidRenderState.speedValue`.
    pub speed_value: f32,
    pub is_fall_flying: bool,
    pub age_in_ticks: f32,
    /// `swingAnimation`: 0 while no swing runs.
    pub swing_animation: f32,
    pub is_baby: bool,
    pub is_crouching: bool,
    pub is_passenger: bool,
    pub has_main_hand_item: bool,
    /// `ZombifiedPiglinRenderState.isAggressive`, for a zombified piglin;
    /// `None` for the piglin and the brute.
    pub zombified_aggressive: Option<bool>,
    pub piglin: PiglinAnims,
}

/// The part indices the piglin models pose. The armour meshes have no ears.
struct Parts {
    head: usize,
    body: usize,
    right_arm: usize,
    left_arm: usize,
    right_leg: usize,
    left_leg: usize,
    /// Left, then right.
    ears: Option<[usize; 2]>,
}

impl Parts {
    fn find(model: &BakedEntityModel) -> Option<Self> {
        let find = |name| find_part(&model.parts, name);
        Some(Self {
            head: find("head")?,
            body: find("body")?,
            right_arm: find("right_arm")?,
            left_arm: find("left_arm")?,
            right_leg: find("right_leg")?,
            left_leg: find("left_leg")?,
            ears: find("left_ear")
                .zip(find("right_ear"))
                .map(<[usize; 2]>::from),
        })
    }

    fn arm(&self, right: bool) -> usize {
        if right { self.right_arm } else { self.left_arm }
    }
}

/// Vanilla `AnimationUtils.bobArms`.
fn bob_arms(m: &mut ModelPose, p: &Parts, age_in_ticks: f32) {
    for (arm, side) in [(p.right_arm, 1.0), (p.left_arm, -1.0)] {
        let (x, z) = bob_arm(age_in_ticks, side);
        m.rot[arm].x += x;
        m.rot[arm].z += z;
    }
}

/// Vanilla `HumanoidModel.setupAttackAnimation`'s `WHACK` swing.
// TODO: the swinging hand (pomme's swing doesn't keep the `Animate` packet's
// hand, so the main arm swings) and the `STAB` swing.
fn humanoid_attack(m: &mut ModelPose, p: &Parts, s: &PiglinState) {
    let swing = s.swing_animation;
    if swing <= 0.0 {
        return;
    }
    let swing_right = !s.piglin.left_handed;
    m.rot[p.body].y = mth_sin(swing.sqrt() * (PI * 2.0)) * 0.2;
    if !swing_right {
        m.rot[p.body].y *= -1.0;
    }
    let age_scale = if s.is_baby { 0.5 } else { 1.0 };
    let body_y = m.rot[p.body].y;
    m.pos[p.right_arm].z = mth_sin(body_y) * 5.0 * age_scale;
    m.pos[p.right_arm].x = -mth_cos(body_y) * 5.0 * age_scale;
    m.pos[p.left_arm].z = -mth_sin(body_y) * 5.0 * age_scale;
    m.pos[p.left_arm].x = mth_cos(body_y) * 5.0 * age_scale;
    m.rot[p.right_arm].y += body_y;
    m.rot[p.left_arm].y += body_y;
    m.rot[p.left_arm].x += body_y;
    // `Ease.outQuart`.
    let out_quart = 1.0 - (1.0 - swing).powi(2).powi(2);
    let aa = mth_sin(out_quart * PI);
    let bb = mth_sin(swing * PI) * -(m.rot[p.head].x - 0.7) * 0.75;
    let attack_arm = &mut m.rot[p.arm(swing_right)];
    attack_arm.x -= aa * 1.2 + bb;
    attack_arm.y += body_y * 2.0;
    attack_arm.z += mth_sin(swing * PI) * -0.4;
}

/// Vanilla `AnimationUtils.swingWeaponDown`.
fn swing_weapon_down(
    m: &mut ModelPose,
    p: &Parts,
    main_right: bool,
    attack_time: f32,
    age_in_ticks: f32,
) {
    let attack2 = mth_sin(attack_time * PI);
    let attack = mth_sin((1.0 - (1.0 - attack_time) * (1.0 - attack_time)) * PI);
    m.rot[p.right_arm].z = 0.0;
    m.rot[p.left_arm].z = 0.0;
    m.rot[p.right_arm].y = 0.15707964;
    m.rot[p.left_arm].y = -0.15707964;
    let (main, off) = (p.arm(main_right), p.arm(!main_right));
    m.rot[main].x = -1.8849558 + mth_cos(age_in_ticks * 0.09) * 0.15;
    m.rot[off].x = -0.0 + mth_cos(age_in_ticks * 0.19) * 0.5;
    m.rot[main].x += attack2 * 2.2 - attack * 0.4;
    m.rot[off].x += attack2 * 1.2 - attack * 0.4;
    bob_arms(m, p, age_in_ticks);
}

/// Vanilla `AnimationUtils.animateCrossbowHold`.
fn animate_crossbow_hold(m: &mut ModelPose, p: &Parts, holding_in_right_arm: bool) {
    let head = m.rot[p.head];
    let sign = if holding_in_right_arm { 1.0 } else { -1.0 };
    let holding = &mut m.rot[p.arm(holding_in_right_arm)];
    holding.y = -0.3 * sign + head.y;
    holding.x = -1.5707964 + head.x + 0.1;
    let shooting = &mut m.rot[p.arm(!holding_in_right_arm)];
    shooting.y = 0.6 * sign + head.y;
    shooting.x = -1.5 + head.x;
}

/// Vanilla `AnimationUtils.animateCrossbowCharge`.
fn animate_crossbow_charge(
    m: &mut ModelPose,
    p: &Parts,
    ticks_using_item: f32,
    holding_in_right_arm: bool,
) {
    let sign = if holding_in_right_arm { 1.0 } else { -1.0 };
    let holding = &mut m.rot[p.arm(holding_in_right_arm)];
    holding.y = -0.8 * sign;
    holding.x = -0.97079635;
    let use_ticks = ticks_using_item.clamp(0.0, CROSSBOW_CHARGE_DURATION);
    let lerp_alpha = use_ticks / CROSSBOW_CHARGE_DURATION;
    let pulling = &mut m.rot[p.arm(!holding_in_right_arm)];
    pulling.y = super::lerp(lerp_alpha, 0.4, 0.85) * sign;
    pulling.x = super::lerp(lerp_alpha, -0.97079635, -1.5707964);
}

/// Vanilla `HumanoidModel.setupAnim`, `AbstractPiglinModel.setupAnim` and
/// `PiglinModel.setupAnim` (or, for a zombified piglin,
/// `ZombifiedPiglinModel.setupAttackAnimation`), on whichever of their parts
/// `model` has: the body or an armour mesh.
// TODO: `HumanoidModel.setupSwimAnimation`, and the `SPEAR` arm pose
// (`HumanoidMobRenderer.getArmPose`).
pub fn compute_piglin_anim(model: &BakedEntityModel, s: &PiglinState) -> PartAnim {
    let mut m = ModelPose::new(model);
    let Some(p) = Parts::find(model) else {
        return m.emit(model);
    };
    let main_right = !s.piglin.left_handed;
    let pose = s.piglin.arm_pose;

    m.rot[p.head].x = s.head_x_rot_deg * (PI / 180.0);
    m.rot[p.head].y = s.local_head_y_rot_deg * (PI / 180.0);
    if s.is_fall_flying {
        m.rot[p.head].x = -0.7853982;
    }
    let (pos, speed, speed_value) = (s.walk_pos, s.walk_speed, s.speed_value);
    m.rot[p.right_arm].x = mth_cos(pos * 0.6662 + PI) * 2.0 * speed * 0.5 / speed_value;
    m.rot[p.left_arm].x = mth_cos(pos * 0.6662) * 2.0 * speed * 0.5 / speed_value;
    m.rot[p.right_leg] = Vec3::new(
        mth_cos(pos * 0.6662) * 1.4 * speed / speed_value,
        0.005,
        0.005,
    );
    m.rot[p.left_leg] = Vec3::new(
        mth_cos(pos * 0.6662 + PI) * 1.4 * speed / speed_value,
        -0.005,
        -0.005,
    );
    if s.is_passenger {
        m.rot[p.right_arm].x += -0.62831855;
        m.rot[p.left_arm].x += -0.62831855;
        m.rot[p.right_leg] = Vec3::new(-1.4137167, 0.31415927, 0.07853982);
        m.rot[p.left_leg] = Vec3::new(-1.4137167, -0.31415927, -0.07853982);
    }
    // `poseRightArm` / `poseLeftArm`: `HumanoidMobRenderer.getArmPose` is
    // `EMPTY` for both arms.
    m.rot[p.right_arm].y = 0.0;
    m.rot[p.left_arm].y = 0.0;
    match s.zombified_aggressive {
        Some(aggressive) => {
            humanoid_attack(&mut m, &p, s);
            let raise_arms = !s.is_baby || !s.has_main_hand_item;
            [m.rot[p.right_arm], m.rot[p.left_arm]] =
                zombie_arms(aggressive, raise_arms, s.swing_animation);
        }
        None if s.swing_animation > 0.0 && pose == PiglinArmPose::AttackingWithMeleeWeapon => {
            swing_weapon_down(&mut m, &p, main_right, s.swing_animation, s.age_in_ticks);
        }
        None => humanoid_attack(&mut m, &p, s),
    }
    if s.is_crouching {
        m.rot[p.body].x = 0.5;
        m.rot[p.right_arm].x += 0.4;
        m.rot[p.left_arm].x += 0.4;
        m.pos[p.right_leg].z += 4.0;
        m.pos[p.left_leg].z += 4.0;
        m.pos[p.head].y += 4.2;
        m.pos[p.body].y += 3.2;
        m.pos[p.left_arm].y += 3.2;
        m.pos[p.right_arm].y += 3.2;
    }
    bob_arms(&mut m, &p, s.age_in_ticks);

    let default_angle = if s.is_baby {
        BABY_EAR_ANGLE_IN_DEGREES
    } else {
        ADULT_EAR_ANGLE_IN_DEGREES
    } * (PI / 180.0);
    let frequency = s.age_in_ticks * 0.1 + s.walk_pos * 0.5;
    let amplitude = 0.08 + s.walk_speed * 0.4;
    if let Some([left_ear, right_ear]) = p.ears {
        m.rot[left_ear].z = -default_angle - mth_cos(frequency * 1.2) * amplitude;
        m.rot[right_ear].z = default_angle + mth_cos(frequency) * amplitude;
    }

    if s.zombified_aggressive.is_none() {
        match pose {
            PiglinArmPose::Dancing => {
                let dance_pos = s.age_in_ticks / 60.0;
                if let Some([left_ear, right_ear]) = p.ears {
                    m.rot[right_ear].z = 0.5235988 + PI / 180.0 * mth_sin(dance_pos * 30.0) * 10.0;
                    m.rot[left_ear].z = -0.5235988 - PI / 180.0 * mth_cos(dance_pos * 30.0) * 10.0;
                }
                m.pos[p.head].x += mth_sin(dance_pos * 10.0);
                m.pos[p.head].y += mth_sin(dance_pos * 40.0) + 0.4;
                m.rot[p.right_arm].z = PI / 180.0 * (70.0 + mth_cos(dance_pos * 40.0) * 10.0);
                m.rot[p.left_arm].z = -m.rot[p.right_arm].z;
                m.pos[p.right_arm].y += mth_sin(dance_pos * 40.0) * 0.5 - 0.5;
                m.pos[p.left_arm].y += mth_sin(dance_pos * 40.0) * 0.5 + 0.5;
                m.pos[p.body].y += mth_sin(dance_pos * 40.0) * 0.35;
            }
            PiglinArmPose::AttackingWithMeleeWeapon if s.swing_animation == 0.0 => {
                // `holdWeaponHigh`.
                m.rot[p.arm(main_right)].x = -1.8;
            }
            PiglinArmPose::CrossbowHold => animate_crossbow_hold(&mut m, &p, main_right),
            PiglinArmPose::CrossbowCharge => {
                animate_crossbow_charge(&mut m, &p, s.piglin.ticks_using_item, main_right)
            }
            PiglinArmPose::AdmiringItem => {
                m.rot[p.head].x = 0.5;
                m.rot[p.head].y = 0.0;
                let off = &mut m.rot[p.arm(!main_right)];
                off.y = if main_right { 0.5 } else { -0.5 };
                off.x = -0.9;
            }
            _ => {}
        }
    }
    m.emit(model)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(piglin: PiglinAnims) -> PiglinState {
        PiglinState {
            head_x_rot_deg: 0.0,
            local_head_y_rot_deg: 0.0,
            walk_pos: 0.0,
            walk_speed: 0.0,
            speed_value: 1.0,
            is_fall_flying: false,
            age_in_ticks: 0.0,
            swing_animation: 0.0,
            is_baby: false,
            is_crouching: false,
            is_passenger: false,
            has_main_hand_item: false,
            zombified_aggressive: None,
            piglin,
        }
    }

    #[test]
    fn the_adult_mesh_keeps_the_player_overlays_and_drops_the_hat() {
        let model = bake_piglin_model();
        let head = &model.parts[find_part(&model.parts, "head").unwrap()];
        assert_eq!(head.cubes.len(), 4);
        assert!(head.cubes.iter().all(|c| c.deformation == 0.0));
        for limb in ["body", "right_arm", "left_arm", "right_leg", "left_leg"] {
            let part = &model.parts[find_part(&model.parts, limb).unwrap()];
            assert_eq!(part.cubes[1].deformation, 0.25, "{limb}");
        }
        let ear = find_part(&model.parts, "left_ear").unwrap();
        assert_eq!(model.parts[ear].parent, find_part(&model.parts, "head"));
    }

    #[test]
    fn baby_ears_hang_off_their_pivots() {
        let model = bake_baby_piglin_model();
        for side in ["left_ear", "right_ear"] {
            let pivot = find_part(&model.parts, side).unwrap();
            let ear = find_part(&model.parts, &format!("{side}_r1")).unwrap();
            assert_eq!(model.parts[pivot].parent, find_part(&model.parts, "head"));
            assert_eq!(model.parts[ear].parent, Some(pivot));
        }
    }

    /// `AbstractPiglinModel.setupAnim` at rest: the ears sit at their
    /// default angle plus the 0.08 idle flap.
    #[test]
    fn ears_flap_about_their_default_angle() {
        let model = bake_piglin_model();
        let anim = compute_piglin_anim(&model, &state(PiglinAnims::default()));
        let adult = 30.0 * (PI / 180.0);
        assert_eq!(anim.rotation_of(&model, "left_ear").z, -adult - 0.08);
        assert_eq!(anim.rotation_of(&model, "right_ear").z, adult + 0.08);
    }

    #[test]
    fn a_crossbow_holder_aims_both_arms() {
        let model = bake_piglin_model();
        let anim = compute_piglin_anim(
            &model,
            &state(PiglinAnims {
                arm_pose: PiglinArmPose::CrossbowHold,
                ..Default::default()
            }),
        );
        let right = anim.rotation_of(&model, "right_arm");
        let left = anim.rotation_of(&model, "left_arm");
        assert_eq!((right.x, right.y), (-1.5707964 + 0.1, -0.3));
        assert_eq!((left.x, left.y), (-1.5, 0.6));
    }

    #[test]
    fn an_idle_melee_attacker_holds_its_weapon_high_in_its_main_arm() {
        let model = bake_piglin_model();
        let attacking = PiglinAnims {
            arm_pose: PiglinArmPose::AttackingWithMeleeWeapon,
            left_handed: true,
            ..Default::default()
        };
        let anim = compute_piglin_anim(&model, &state(attacking));
        assert_eq!(anim.rotation_of(&model, "left_arm").x, -1.8);
    }

    /// `animateZombieArms`: arms out, unless a baby holds something.
    #[test]
    fn zombified_piglins_raise_their_arms_unless_a_baby_holds_an_item() {
        let adult = bake_piglin_model();
        let mut s = state(PiglinAnims::default());
        s.zombified_aggressive = Some(false);
        let anim = compute_piglin_anim(&adult, &s);
        assert_eq!(anim.rotation_of(&adult, "right_arm").y, -0.1);
        assert!((anim.rotation_of(&adult, "right_arm").x + PI / 2.25).abs() < 0.06);

        let baby = bake_baby_piglin_model();
        s.is_baby = true;
        s.has_main_hand_item = true;
        let anim = compute_piglin_anim(&baby, &s);
        assert!(anim.rotation_of(&baby, "right_arm").x.abs() < 0.06);
    }

    #[test]
    fn dancing_moves_the_head_and_arms() {
        let model = bake_piglin_model();
        let mut s = state(PiglinAnims {
            arm_pose: PiglinArmPose::Dancing,
            ..Default::default()
        });
        s.age_in_ticks = 30.0;
        let anim = compute_piglin_anim(&model, &s);
        let head_y = mth_sin(0.5 * 40.0) + 0.4;
        assert_eq!(anim.translation_of(&model, "head").y, head_y);
        let right_z = anim.rotation_of(&model, "right_arm").z;
        assert!(right_z > 1.0);
    }

    #[test]
    fn armor_follows_the_piglin_pose_without_ears() {
        let armor = bake_piglin_armor_model(HumanoidArmorSlot::Head);
        assert!(find_part(&armor.parts, "left_ear").is_none());
        let head = &armor.parts[find_part(&armor.parts, "head").unwrap()];
        assert!((head.cubes[0].deformation - 1.02).abs() < 1e-6);
        let body = bake_piglin_model();
        let mut s = state(PiglinAnims::default());
        s.head_x_rot_deg = 20.0;
        s.walk_speed = 0.5;
        let (on_armor, on_body) = (
            compute_piglin_anim(&armor, &s),
            compute_piglin_anim(&body, &s),
        );
        for part in ["head", "right_arm", "left_leg"] {
            assert_eq!(
                on_armor.rotation_of(&armor, part),
                on_body.rotation_of(&body, part),
                "{part}"
            );
        }
    }
}
