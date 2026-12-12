//! Camel: `AdultCamelModel`/`BabyCamelModel`/`CamelSaddleModel` meshes,
//! `CamelModel.setupAnim`, and the `CamelAnimation` / `CamelBabyAnimation`
//! keyframe tables (converted mechanically from the decompiled definitions).

use glam::Vec3;

use super::{
    BakedEntityModel, EntityPart, KfAnim, KfChannel, KfDeltas, KfTarget, Kfi, PartAnim,
    apply_kf_anim, apply_kf_walk, bake_model, deformed, find_part, head_rotation, kf, mirrored,
    part_index, vbox, vpart,
};

const MAX_WALK_ANIMATION_SPEED: f32 = 2.0;
const WALK_ANIMATION_SCALE_FACTOR: f32 = 2.5;
/// `Camel.DASH_COOLDOWN_TICKS`.
const DASH_COOLDOWN_TICKS: f32 = 55.0;
const SADDLE_INFLATE: f32 = 0.05;

const ROOT: usize = 0;
const BODY: usize = 1;
const HEAD: usize = 4;

/// The adult mesh's parts, shared with the saddle mesh. `root` carries
/// the walk animation's roll, so every other part hangs off it.
fn adult_parts() -> Vec<EntityPart> {
    let leg = |name: &str, x: f32, z: f32, uv: (i32, i32)| {
        vpart(
            name,
            Some(ROOT),
            Vec3::new(x, 1.0, z),
            vec![vbox(uv, (-2.5, 2.0, -2.5), (5.0, 21.0, 5.0))],
        )
    };
    vec![
        vpart("root", None, Vec3::ZERO, vec![]),
        vpart(
            "body",
            Some(ROOT),
            Vec3::new(0.0, 4.0, 9.5),
            vec![vbox((0, 25), (-7.5, -12.0, -23.5), (15.0, 12.0, 27.0))],
        ),
        vpart(
            "hump",
            Some(BODY),
            Vec3::new(0.0, -12.0, -10.0),
            vec![vbox((74, 0), (-4.5, -5.0, -5.5), (9.0, 5.0, 11.0))],
        ),
        vpart(
            "tail",
            Some(BODY),
            Vec3::new(0.0, -9.0, 3.5),
            vec![vbox((122, 0), (-1.5, 0.0, 0.0), (3.0, 14.0, 0.0))],
        ),
        vpart(
            "head",
            Some(BODY),
            Vec3::new(0.0, -3.0, -19.5),
            vec![
                vbox((60, 24), (-3.5, -7.0, -15.0), (7.0, 8.0, 19.0)),
                vbox((21, 0), (-3.5, -21.0, -15.0), (7.0, 14.0, 7.0)),
                vbox((50, 0), (-2.5, -21.0, -21.0), (5.0, 5.0, 6.0)),
            ],
        ),
        vpart(
            "left_ear",
            Some(HEAD),
            Vec3::new(2.5, -21.0, -9.5),
            vec![vbox((45, 0), (-0.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "right_ear",
            Some(HEAD),
            Vec3::new(-2.5, -21.0, -9.5),
            vec![vbox((67, 0), (-2.5, 0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        leg("left_hind_leg", 4.9, 9.5, (58, 16)),
        leg("right_hind_leg", -4.9, 9.5, (94, 16)),
        leg("left_front_leg", 4.9, -10.5, (0, 0)),
        leg("right_front_leg", -4.9, -10.5, (0, 26)),
    ]
}

/// Vanilla `AdultCamelModel.createBodyLayer`, 128x128.
pub fn bake_camel_model() -> BakedEntityModel {
    bake_model(adult_parts(), 128, 128)
}

/// Vanilla `BabyCamelModel.createBodyLayer`, 64x64.
pub fn bake_baby_camel_model() -> BakedEntityModel {
    let leg = |name: &str, x: f32, z: f32, uv: (i32, i32)| {
        vpart(
            name,
            Some(ROOT),
            Vec3::new(x, 11.5, z),
            vec![vbox(uv, (-1.5, -0.5, -1.5), (3.0, 13.0, 3.0))],
        )
    };
    let parts = vec![
        vpart("root", None, Vec3::ZERO, vec![]),
        vpart(
            "body",
            Some(ROOT),
            Vec3::new(0.0, 7.0, 0.0),
            vec![vbox((0, 14), (-4.5, -4.0, -8.0), (9.0, 8.0, 16.0))],
        ),
        vpart(
            "tail",
            Some(BODY),
            Vec3::new(0.0, -1.5, 8.05),
            vec![vbox((50, 38), (-1.5, -0.5, 0.0), (3.0, 9.0, 0.0))],
        ),
        vpart(
            "head",
            Some(BODY),
            Vec3::new(0.0, 1.0, -7.5),
            vec![
                vbox((20, 0), (-2.5, -3.0, -7.5), (5.0, 5.0, 7.0)),
                vbox((0, 0), (-2.5, -12.0, -7.5), (5.0, 9.0, 5.0)),
                vbox((0, 14), (-2.5, -12.0, -10.5), (5.0, 4.0, 3.0)),
            ],
        ),
        vpart(
            "right_ear",
            Some(3),
            Vec3::new(-2.5, -11.0, -4.0),
            vec![vbox((37, 0), (-3.0, -0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        vpart(
            "left_ear",
            Some(3),
            Vec3::new(2.5, -11.0, -4.0),
            vec![vbox((47, 0), (0.0, -0.5, -1.0), (3.0, 1.0, 2.0))],
        ),
        leg("right_front_leg", -3.0, -5.5, (36, 14)),
        leg("left_front_leg", 3.0, -5.5, (48, 14)),
        leg("left_hind_leg", 3.0, 5.5, (12, 38)),
        leg("right_hind_leg", -3.0, 5.5, (0, 38)),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `CamelSaddleModel.createSaddleLayer`, 128x128: the adult mesh
/// plus the saddle, reins and bridle.
pub fn bake_camel_saddle_model() -> BakedEntityModel {
    let inflated = |uv, origin, size| deformed(vbox(uv, origin, size), SADDLE_INFLATE);
    let mut parts = adult_parts();
    parts.extend([
        vpart(
            "saddle",
            Some(BODY),
            Vec3::ZERO,
            vec![
                inflated((74, 64), (-4.5, -17.0, -15.5), (9.0, 5.0, 11.0)),
                inflated((92, 114), (-3.5, -20.0, -15.5), (7.0, 3.0, 11.0)),
                inflated((0, 89), (-7.5, -12.0, -23.5), (15.0, 12.0, 27.0)),
            ],
        ),
        vpart(
            "reins",
            Some(HEAD),
            Vec3::ZERO,
            vec![
                vbox((98, 42), (3.51, -18.0, -17.0), (0.0, 7.0, 15.0)),
                vbox((84, 57), (-3.5, -18.0, -2.0), (7.0, 7.0, 0.0)),
                vbox((98, 42), (-3.51, -18.0, -17.0), (0.0, 7.0, 15.0)),
            ],
        ),
        vpart(
            "bridle",
            Some(HEAD),
            Vec3::ZERO,
            vec![
                inflated((60, 87), (-3.5, -7.0, -15.0), (7.0, 8.0, 19.0)),
                inflated((21, 64), (-3.5, -21.0, -15.0), (7.0, 14.0, 7.0)),
                inflated((50, 64), (-2.5, -21.0, -21.0), (5.0, 5.0, 6.0)),
                vbox((74, 70), (2.5, -19.0, -18.0), (1.0, 2.0, 2.0)),
                mirrored(vbox((74, 70), (-3.5, -19.0, -18.0), (1.0, 2.0, 2.0))),
            ],
        ),
    ]);
    bake_model(parts, 128, 128)
}

/// `CamelRenderState`: the jump cooldown in ticks and the five
/// `AnimationState` clocks (seconds since start; `None` = stopped).
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct CamelAnims {
    pub jump_cooldown: f32,
    pub sit: Option<f32>,
    pub sit_pose: Option<f32>,
    pub stand_up: Option<f32>,
    pub idle: Option<f32>,
    pub dash: Option<f32>,
}

/// One mesh's `CamelModel` constructor arguments.
struct CamelTables {
    walk: &'static KfAnim,
    sit: &'static KfAnim,
    sit_pose: &'static KfAnim,
    stand_up: &'static KfAnim,
    idle: &'static KfAnim,
    dash: &'static KfAnim,
}

static ADULT: CamelTables = CamelTables {
    walk: &CAMEL_WALK,
    sit: &CAMEL_SIT,
    sit_pose: &CAMEL_SIT_POSE,
    stand_up: &CAMEL_STANDUP,
    idle: &CAMEL_IDLE,
    dash: &CAMEL_DASH,
};

static BABY: CamelTables = CamelTables {
    walk: &CAMEL_BABY_WALK,
    sit: &CAMEL_BABY_SIT,
    sit_pose: &CAMEL_BABY_SIT_POSE,
    stand_up: &CAMEL_BABY_STANDUP,
    idle: &CAMEL_BABY_IDLE,
    dash: &CAMEL_BABY_DASH,
};

/// Vanilla `CamelModel.setupAnim` (and `CamelSaddleModel`'s reins). The
/// saddle layer's mesh is an adult one whatever the camel's age.
#[allow(clippy::too_many_arguments)]
pub fn compute_camel_anim(
    model: &BakedEntityModel,
    head_x_rot_deg: f32,
    local_head_y_rot_deg: f32,
    walk_pos: f32,
    walk_speed: f32,
    is_baby: bool,
    is_ridden: bool,
    a: &CamelAnims,
) -> PartAnim {
    let saddle_reins = find_part(&model.parts, "reins");
    let t = if is_baby && saddle_reins.is_none() {
        &BABY
    } else {
        &ADULT
    };
    let y_rot = local_head_y_rot_deg.clamp(-30.0, 30.0);
    let mut x_rot = head_x_rot_deg.clamp(-25.0, 45.0);
    if a.jump_cooldown > 0.0 {
        x_rot = (x_rot + 45.0 * a.jump_cooldown / DASH_COOLDOWN_TICKS).clamp(-25.0, 70.0);
    }
    let mut d = KfDeltas::new(model);
    d.set_rot(
        model,
        part_index(&model.parts, "head"),
        head_rotation(x_rot, y_rot),
    );
    apply_kf_walk(
        t.walk,
        model,
        walk_pos,
        walk_speed,
        MAX_WALK_ANIMATION_SPEED,
        WALK_ANIMATION_SCALE_FACTOR,
        &mut d,
    );
    apply_kf_anim(t.sit, model, a.sit, &mut d);
    apply_kf_anim(t.sit_pose, model, a.sit_pose, &mut d);
    apply_kf_anim(t.stand_up, model, a.stand_up, &mut d);
    apply_kf_anim(t.idle, model, a.idle, &mut d);
    apply_kf_anim(t.dash, model, a.dash, &mut d);
    let mut anim = d.emit(model);
    if let Some(reins) = saddle_reins.filter(|_| !is_ridden) {
        anim.scale.push((reins, Vec3::ZERO));
    }
    anim
}

static CAMEL_WALK: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 1.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "root",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 2.5, Cat),
                    kf(1.0, 0.0, 0.0, -2.5, Cat),
                    kf(1.5, 0.0, 0.0, 2.5, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 2.5, 0.0, 0.0, Cat),
                    kf(0.375, -2.5, 0.0, 0.0, Cat),
                    kf(0.75, 2.5, 0.0, 0.0, Cat),
                    kf(1.125, -2.5, 0.0, 0.0, Cat),
                    kf(1.5, 2.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 0.0, 0.0, Cat),
                    kf(0.75, -22.5, 0.0, 0.0, Cat),
                    kf(1.5, 22.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.4583, 0.0, 4.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -22.5, 0.0, 0.0, Cat),
                    kf(0.75, 22.5, 0.0, 0.0, Cat),
                    kf(1.5, -22.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.2083, 0.0, 4.0, 0.0, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -20.4, 0.0, 0.0, Cat),
                    kf(0.75, 22.5, 0.0, 0.0, Cat),
                    kf(1.375, -22.5, 0.0, 0.0, Lin),
                    kf(1.5, -20.4, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -0.21, 0.0, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.0833, 0.0, 4.0, 0.0, Cat),
                    kf(1.375, 0.0, 0.0, 0.0, Lin),
                    kf(1.5, 0.0, -0.21, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 0.0, 0.0, Cat),
                    kf(0.625, -22.5, 0.0, 0.0, Cat),
                    kf(1.5, 22.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.375, 0.0, 4.0, 0.0, Cat),
                    kf(0.625, 0.0, 0.0, 0.0, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.375, 0.0, 0.0, -22.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.125, 0.0, 0.0, -22.5, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.375, 0.0, 0.0, 22.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.125, 0.0, 0.0, 22.5, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 15.94102, -8.42106, 20.94102, Cat),
                    kf(0.75, 15.94102, 8.42106, -20.94102, Cat),
                    kf(1.5, 15.94102, -8.42106, 20.94102, Cat),
                ],
            },
        ],
    }
};

static CAMEL_SIT: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 2.0,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.3, 30.0, 0.0, 0.0, Lin),
                    kf(1.8, 24.0, 0.0, 0.0, Lin),
                    kf(2.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.3, 0.0, 0.0, 1.0, Lin),
                    kf(1.8, 0.0, -6.0, 1.0, Lin),
                    kf(2.0, 0.0, -19.9, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, -30.0, 0.0, 0.0, Lin),
                    kf(1.5, -30.0, 0.0, 0.0, Lin),
                    kf(2.0, -90.0, 10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, -2.0, 11.0, Lin),
                    kf(1.5, 0.0, -2.0, 11.0, Lin),
                    kf(1.7, 0.0, -8.4, 11.4, Lin),
                    kf(2.0, 0.0, -20.6, 12.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, -30.0, 0.0, 0.0, Lin),
                    kf(1.5, -30.0, 0.0, 0.0, Lin),
                    kf(2.0, -90.0, -10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, -2.0, 11.0, Lin),
                    kf(1.5, 0.0, -2.0, 11.0, Lin),
                    kf(1.7, 0.0, -8.4, 11.4, Lin),
                    kf(2.0, 0.0, -20.6, 12.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.5, -10.0, 0.0, 0.0, Lin),
                    kf(1.7, -15.0, -3.0, 0.0, Lin),
                    kf(1.9, -65.0, -9.0, 0.0, Lin),
                    kf(2.0, -90.0, -15.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.5, 0.0, 0.0, 1.0, Lin),
                    kf(1.7, 1.0, -0.62, 0.25, Lin),
                    kf(1.9, 0.5, -11.25, 2.5, Lin),
                    kf(2.0, 1.0, -20.5, 5.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.5, -10.0, 0.0, 0.0, Lin),
                    kf(1.7, -15.0, 3.0, 0.0, Lin),
                    kf(1.9, -65.0, 9.0, 0.0, Lin),
                    kf(2.0, -90.0, 15.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.5, 0.0, 0.0, 1.0, Lin),
                    kf(1.7, -1.0, -0.62, 0.25, Lin),
                    kf(1.9, -0.5, -11.25, 2.5, Lin),
                    kf(2.0, -1.0, -20.5, 5.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.7, -27.5, 0.0, 0.0, Lin),
                    kf(1.5, -21.25, 0.0, 0.0, Lin),
                    kf(2.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 5.0, 0.0, 0.0, Lin),
                    kf(1.7, 5.0, 0.0, 0.0, Lin),
                    kf(1.9, 80.0, 0.0, 0.0, Lin),
                    kf(2.0, 50.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

static CAMEL_SIT_POSE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 1.0,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(1.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, -19.9, 0.0, Lin), kf(1.0, 0.0, -19.9, 0.0, Lin)],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 10.0, 0.0, Lin),
                    kf(1.0, -90.0, 10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -20.6, 12.0, Lin),
                    kf(1.0, 0.0, -20.6, 12.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -10.0, 0.0, Lin),
                    kf(1.0, -90.0, -10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -20.6, 12.0, Lin),
                    kf(1.0, 0.0, -20.6, 12.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -15.0, 0.0, Lin),
                    kf(1.0, -90.0, -15.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 1.0, -20.5, 5.0, Lin), kf(1.0, 1.0, -20.5, 5.0, Lin)],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 15.0, 0.0, Lin),
                    kf(1.0, -90.0, 15.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -1.0, -20.5, 5.0, Lin),
                    kf(1.0, -1.0, -20.5, 5.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(1.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 50.0, 0.0, 0.0, Lin), kf(1.0, 50.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

static CAMEL_STANDUP: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 2.6,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.7, -17.5, 0.0, 0.0, Cat),
                    kf(1.8, -17.83, 0.0, 0.0, Cat),
                    kf(2.3, -5.83, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -19.9, 0.0, Lin),
                    kf(0.7, 0.0, -19.9, -3.0, Lin),
                    kf(1.4, 0.0, -12.76, -4.0, Cat),
                    kf(1.8, 0.0, -10.1, -4.0, Cat),
                    kf(2.3, 0.0, -2.9, -2.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 10.0, 0.0, Lin),
                    kf(0.5, -90.0, 10.0, 0.0, Lin),
                    kf(1.1, -49.06, 10.0, 0.0, Lin),
                    kf(1.8, -22.5, 10.0, 0.0, Lin),
                    kf(2.3, -25.0, 10.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -20.6, 12.0, Lin),
                    kf(0.5, 0.0, -20.6, 8.0, Lin),
                    kf(1.1, 0.0, -7.14, 4.42, Lin),
                    kf(1.8, 0.0, -1.27, -1.33, Lin),
                    kf(2.3, 0.0, -1.27, -0.33, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -10.0, 0.0, Lin),
                    kf(0.5, -90.0, -10.0, 0.0, Lin),
                    kf(1.1, -49.06, -10.0, 0.0, Lin),
                    kf(1.8, -22.5, -10.0, 0.0, Lin),
                    kf(2.3, -25.0, -10.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -20.6, 12.0, Lin),
                    kf(0.5, 0.0, -20.6, 8.0, Lin),
                    kf(1.1, 0.0, -7.14, 4.42, Lin),
                    kf(1.8, 0.0, -1.27, -1.33, Lin),
                    kf(2.3, 0.0, -1.27, -0.33, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -15.0, 0.0, Lin),
                    kf(0.3, -90.0, 0.0, 0.0, Lin),
                    kf(0.6, -90.0, 0.0, 0.0, Lin),
                    kf(1.1, -60.0, 0.0, 0.0, Lin),
                    kf(1.9, 35.0, 0.0, 0.0, Lin),
                    kf(2.2, 30.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 1.0, -20.5, 5.0, Lin),
                    kf(0.3, -2.0, -20.5, 3.0, Lin),
                    kf(0.6, -2.0, -20.5, 3.0, Lin),
                    kf(1.1, -2.0, -10.5, 2.0, Lin),
                    kf(1.5, -2.0, -0.4, -3.9, Lin),
                    kf(1.9, -2.0, -4.3, -9.8, Lin),
                    kf(2.2, -1.0, -2.5, -5.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 15.0, 0.0, Lin),
                    kf(0.3, -90.0, 0.0, 0.0, Lin),
                    kf(0.6, -90.0, 0.0, 0.0, Lin),
                    kf(1.1, -60.0, 0.0, 0.0, Lin),
                    kf(1.9, 35.0, 0.0, 0.0, Lin),
                    kf(2.2, 30.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -1.0, -20.5, 5.0, Lin),
                    kf(0.3, 2.0, -20.5, 3.0, Lin),
                    kf(0.6, 2.0, -20.5, 3.0, Lin),
                    kf(1.1, 2.0, -10.5, 2.0, Lin),
                    kf(1.5, 2.0, -0.4, -3.9, Lin),
                    kf(1.9, 2.0, -4.3, -9.8, Lin),
                    kf(2.2, 1.0, -2.5, -5.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.3, 0.0, 0.0, 0.0, Lin),
                    kf(0.8, 55.0, 0.0, 0.0, Lin),
                    kf(2.0, 65.0, 0.0, 0.0, Lin),
                    kf(2.4, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 50.0, 0.0, 0.0, Lin),
                    kf(0.4, 55.0, 0.0, 0.0, Lin),
                    kf(0.9, 55.0, 0.0, 0.0, Lin),
                    kf(1.5, 17.5, 0.0, 0.0, Lin),
                    kf(2.6, 5.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

static CAMEL_DASH: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 0.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 5.0, 0.0, 0.0, Lin), kf(0.5, 5.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 67.5, 0.0, 0.0, Cat),
                    kf(0.125, 112.5, 0.0, 0.0, Cat),
                    kf(0.25, 67.5, 0.0, 0.0, Cat),
                    kf(0.375, 112.5, 0.0, 0.0, Cat),
                    kf(0.5, 67.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 10.0, 0.0, 0.0, Cat),
                    kf(0.125, 0.0, 0.0, 0.0, Cat),
                    kf(0.25, 10.0, 0.0, 0.0, Cat),
                    kf(0.375, 0.0, 0.0, 0.0, Cat),
                    kf(0.5, 10.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 44.97272, 1.76749, -1.76833, Cat),
                    kf(0.125, -90.0, 0.0, 0.0, Cat),
                    kf(0.25, 44.97272, 1.76749, -1.76833, Cat),
                    kf(0.375, -90.0, 0.0, 0.0, Cat),
                    kf(0.5, 44.97272, 1.76749, -1.76833, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 0.0, 0.0, Cat),
                    kf(0.125, 44.97272, -1.76749, 1.76833, Cat),
                    kf(0.25, -90.0, 0.0, 0.0, Cat),
                    kf(0.375, 44.97272, -1.76749, 1.76833, Cat),
                    kf(0.5, -90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, 0.0, 0.0, Cat),
                    kf(0.125, -45.0, 0.0, 0.0, Cat),
                    kf(0.25, 90.0, 0.0, 0.0, Cat),
                    kf(0.375, -45.0, 0.0, 0.0, Cat),
                    kf(0.5, 90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -45.0, 0.0, 0.0, Cat),
                    kf(0.125, 90.0, 0.0, 0.0, Cat),
                    kf(0.25, -45.0, 0.0, 0.0, Cat),
                    kf(0.375, 90.0, 0.0, 0.0, Cat),
                    kf(0.5, -45.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, -67.5, 0.0, Lin), kf(0.5, 0.0, -67.5, 0.0, Lin)],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 67.5, 0.0, Lin), kf(0.5, 0.0, 67.5, 0.0, Lin)],
            },
        ],
    }
};

static CAMEL_IDLE: KfAnim = {
    use Kfi::Cat;
    KfAnim {
        length: 4.0,
        looping: false,
        channels: &[
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 5.0, 0.0, 0.0, Cat),
                    kf(1.0, 4.98107, 0.43523, -4.98107, Cat),
                    kf(3.0, 4.9872, -0.29424, 3.36745, Cat),
                    kf(4.0, 5.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(2.0, -2.5, 0.0, 0.0, Cat),
                    kf(4.0, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(2.5, 0.0, 0.0, -45.0, Cat),
                    kf(2.625, 0.0, 0.0, 22.5, Cat),
                    kf(2.75, 0.0, 0.0, -45.0, Cat),
                    kf(2.875, 0.0, 0.0, 22.5, Cat),
                    kf(3.0, 0.0, 0.0, -45.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(2.5, 0.0, 0.0, 45.0, Cat),
                    kf(2.625, 0.0, 0.0, -22.5, Cat),
                    kf(2.75, 0.0, 0.0, 45.0, Cat),
                    kf(2.875, 0.0, 0.0, -22.5, Cat),
                    kf(3.0, 0.0, 0.0, 45.0, Cat),
                ],
            },
        ],
    }
};

static CAMEL_BABY_WALK: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 1.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "root",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 2.5, Lin),
                    kf(0.75, 0.0, 0.0, -2.5, Cat),
                    kf(1.5, 0.0, 0.0, 2.5, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 2.5, 0.0, 0.0, Lin),
                    kf(0.375, -2.5, 0.0, 0.0, Cat),
                    kf(0.75, 2.5, 0.0, 0.0, Cat),
                    kf(1.125, -2.5, 0.0, 0.0, Cat),
                    kf(1.5, 2.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.4583, 0.0, 0.0, 0.1, Lin)],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -22.5, 0.0, 0.0, Lin),
                    kf(0.75, 22.5, 0.0, 0.0, Cat),
                    kf(1.5, -22.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.075, 0.0, 0.0, Lin),
                    kf(0.75, 0.075, 0.0, 0.0, Cat),
                    kf(1.2083, 0.075, 4.0, 0.0, Cat),
                    kf(1.5, 0.075, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 0.0, 0.0, Lin),
                    kf(0.75, -22.5, 0.0, 0.0, Cat),
                    kf(1.5, 22.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.1, 0.0, 0.0, Lin),
                    kf(0.4583, -0.1, 4.0, 0.0, Cat),
                    kf(0.75, -0.1, 0.0, 0.0, Cat),
                    kf(1.5, -0.1, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 0.0, 0.0, Lin),
                    kf(0.375, -9.49, 0.0, 0.0, Cat),
                    kf(0.5833, -17.5, 0.0, 0.0, Cat),
                    kf(1.2083, 7.38, 0.0, 0.0, Lin),
                    kf(1.5, 22.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.1, 0.0, 0.0, Lin),
                    kf(0.25, -0.1, 5.0, 0.0, Cat),
                    kf(0.5833, -0.1, 0.0, -0.1, Cat),
                    kf(1.5, -0.1, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -15.83, 0.0, 0.0, Cat),
                    kf(0.75, 22.5, 0.0, 0.0, Cat),
                    kf(1.0, -7.38, 0.0, 0.0, Cat),
                    kf(1.25, -21.0, 0.0, 0.0, Cat),
                    kf(1.5, -15.83, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.1, 0.0, 0.0, Lin),
                    kf(0.6667, 0.1, 0.0, 0.0, Cat),
                    kf(1.0, 0.1, 4.0, 0.17, Cat),
                    kf(1.2083, 0.1, 0.0, -0.11, Cat),
                    kf(1.5, 0.1, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, 22.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.125, 0.0, 0.0, 22.5, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, -22.5, Cat),
                    kf(0.75, 0.0, 0.0, 0.0, Cat),
                    kf(1.125, 0.0, 0.0, -22.5, Cat),
                    kf(1.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 15.94, -8.42, 20.94, Lin),
                    kf(0.75, 15.94, 8.42, -20.94, Cat),
                    kf(1.5, 15.94, -8.42, 20.94, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -0.6, 0.0, Lin),
                    kf(0.4583, 0.0, -0.6, 0.0, Lin),
                ],
            },
        ],
    }
};

static CAMEL_BABY_STANDUP: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 2.6,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 2.5, 0.0, 0.0, Lin),
                    kf(0.2, 2.5, 0.0, 0.0, Lin),
                    kf(0.9, -12.5, 0.0, 0.0, Lin),
                    kf(1.0, -12.6, 0.0, 0.0, Lin),
                    kf(1.9, 0.0, 0.0, 0.0, Lin),
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -13.25, 0.0, Lin),
                    kf(0.2, 0.0, -13.25, 0.0, Lin),
                    kf(0.3, 0.0, -11.52, -0.85, Lin),
                    kf(0.9, 0.0, -9.4335, -1.6246, Lin),
                    kf(1.0, 0.0, -9.15, -1.58, Lin),
                    kf(1.2, 0.0, -8.5, -1.3, Lin),
                    kf(1.9, 0.0, -1.7, 0.0, Cat),
                    kf(2.3, 0.0, -0.1, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 10.0, 0.0, Lin),
                    kf(0.2, -75.21, 9.37, 2.45, Lin),
                    kf(0.3, -70.21, 9.37, 2.45, Lin),
                    kf(0.8, -40.55, 8.68, 1.23, Lin),
                    kf(1.0, -40.55, 8.68, 1.23, Lin),
                    kf(1.2, -20.45, 7.61, 0.74, Lin),
                    kf(1.5, -20.45, 7.61, 0.74, Lin),
                    kf(1.6, -20.45, 7.61, 0.74, Lin),
                    kf(1.9, 0.0, 0.0, 0.0, Lin),
                    kf(2.1, 0.0, 0.0, 0.0, Lin),
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.1, -11.0, 6.0, Lin),
                    kf(0.2, 0.1, -8.0, 6.0, Lin),
                    kf(0.3, -0.12, -7.18, 5.0, Lin),
                    kf(0.8, -0.9942, -2.3474, 2.2929, Lin),
                    kf(1.0, -0.9942, -2.3474, 2.2929, Lin),
                    kf(1.2, -0.72, -0.6, 1.71, Lin),
                    kf(1.5, -0.72, -0.6, 1.71, Lin),
                    kf(1.6, -0.72, -0.6, 1.71, Lin),
                    kf(1.7, -0.21, -0.55, 1.05, Lin),
                    kf(1.8, -0.21, 0.73, 0.52, Lin),
                    kf(1.9, 0.05, 0.0, 0.0, Lin),
                    kf(2.1, 0.05, 0.0, 0.0, Lin),
                    kf(2.2, 0.0, 0.0, 0.0, Lin),
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -10.0, 0.0, Lin),
                    kf(0.2, -74.2, -9.3, -2.45, Lin),
                    kf(0.3, -69.2, -9.32, -2.4, Lin),
                    kf(0.8, -46.75, -10.0, 0.0, Lin),
                    kf(1.0, -46.75, -10.0, 0.0, Lin),
                    kf(1.2, -24.31, -9.2, 0.0, Lin),
                    kf(1.5, -24.31, -9.2, 0.0, Lin),
                    kf(1.7, -24.31, -9.2, 0.0, Lin),
                    kf(1.9, -12.15, -4.6, 0.0, Lin),
                    kf(2.0, -12.15, -4.6, 0.0, Lin),
                    kf(2.2, 0.0, 0.0, 0.0, Lin),
                    kf(2.5, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -11.0, 6.0, Lin),
                    kf(0.2, 0.0, -7.89, 4.96, Lin),
                    kf(0.3, 0.0, -6.89, 4.96, Lin),
                    kf(0.8, 0.65, -2.98, 3.56, Lin),
                    kf(1.0, 0.65, -2.98, 3.56, Lin),
                    kf(1.2, 0.5, -0.69, 2.47, Lin),
                    kf(1.5, 0.5, -0.69, 2.47, Lin),
                    kf(1.7, 0.5, -0.69, 2.47, Lin),
                    kf(1.9, 0.4, 0.0, 0.0, Lin),
                    kf(2.1, 0.2, 1.0, 0.0, Lin),
                    kf(2.2, -0.025, 0.0, 0.0, Lin),
                    kf(2.3, -0.02, 0.0, 0.0, Lin),
                    kf(2.5, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, -12.0, -0.5, Lin),
                    kf(0.2, -90.0, -12.0, -0.5, Lin),
                    kf(0.5, -89.79, -17.4, -0.8, Lin),
                    kf(0.8, -89.38, -11.59, -0.99, Lin),
                    kf(0.9, -89.09, -7.49, -0.98, Lin),
                    kf(1.0, -88.5, -4.3, -1.0, Lin),
                    kf(1.2, -79.5, -4.3, -1.0, Lin),
                    kf(1.3, -66.11, -4.19, -1.05, Lin),
                    kf(1.5, -47.51, -4.19, -1.05, Lin),
                    kf(1.7, -35.11, -4.19, -1.05, Lin),
                    kf(1.8, -20.63, 0.0, 0.0, Lin),
                    kf(1.9, 5.0, 0.0, 0.0, Lin),
                    kf(2.1, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 1.5, -10.949, 1.9507, Lin),
                    kf(0.2, 1.5, -10.949, 1.9507, Lin),
                    kf(0.5, 1.0, -11.0, 1.75, Lin),
                    kf(0.8, 0.16, -11.11, 0.49, Lin),
                    kf(0.9, -0.81, -10.95, -0.02, Lin),
                    kf(1.0, -0.77, -10.8, -0.94, Lin),
                    kf(1.2, -0.77, -8.7, -0.94, Lin),
                    kf(1.3, -1.6, -6.43, -1.59, Lin),
                    kf(1.5, -1.36, -3.37, -1.65, Lin),
                    kf(1.7, -1.2, -1.33, -1.69, Lin),
                    kf(1.8, -0.6, 2.0, -0.3, Lin),
                    kf(1.9, -0.2, 1.9, -1.0, Lin),
                    kf(2.1, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 12.0, 0.5, Lin),
                    kf(0.2, -90.0, 12.0, 0.5, Lin),
                    kf(0.5, -90.0, 17.5, 1.0, Lin),
                    kf(0.8, -90.0, 8.5, 0.73, Lin),
                    kf(0.9, -90.0, 3.0, 0.37, Lin),
                    kf(1.0, -75.38, 0.0, 0.0, Lin),
                    kf(1.3, -56.38, 0.0, 0.0, Lin),
                    kf(1.5, -30.15, 0.0, 0.0, Lin),
                    kf(1.6, 3.6, 0.0, 0.0, Lin),
                    kf(1.7, 0.0, 0.0, 0.0, Lin),
                    kf(1.9, 0.0, 0.0, 0.0, Lin),
                    kf(2.1, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -1.3, -11.0, 1.95, Lin),
                    kf(0.2, -1.3, -11.0, 1.95, Lin),
                    kf(0.5, -0.7, -10.9, 1.8, Lin),
                    kf(0.8, -0.06, -11.2, 0.21, Lin),
                    kf(0.9, 0.39, -11.2, -0.23, Lin),
                    kf(1.0, 0.24, -8.0, -1.27, Lin),
                    kf(1.3, 0.34, -4.53, -0.8, Lin),
                    kf(1.4, 0.3, -1.88, -0.42, Lin),
                    kf(1.5, 0.25, 0.18, 0.3, Lin),
                    kf(1.6, 0.25, 1.48, -1.75, Lin),
                    kf(1.7, 0.1, 0.0, -0.4, Lin),
                    kf(1.9, 0.1, 0.0, 0.0, Lin),
                    kf(2.1, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -4.75, 0.0, 0.0, Lin),
                    kf(0.2, 5.65, 0.0, 0.0, Lin),
                    kf(0.5, 40.0, 0.0, 0.0, Lin),
                    kf(1.5, 46.68, 0.0, 0.0, Cat),
                    kf(1.6, 37.5, 0.0, 0.0, Cat),
                    kf(2.0, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.8368, 1.9553, Lin),
                    kf(1.8, 0.0, -0.95, 1.5, Lin),
                    kf(2.3, 0.0, -0.95, 1.42, Lin),
                    kf(2.6, 0.0, -0.95, 1.42, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 46.5, 0.0, 0.0, Lin),
                    kf(0.2, 46.5, 0.0, 0.0, Lin),
                    kf(0.3, 39.0, 0.0, 0.0, Lin),
                    kf(0.5, 40.75, 0.0, 0.0, Lin),
                    kf(0.7, 47.0, 0.0, 0.0, Lin),
                    kf(0.8, 49.5, 0.0, 0.0, Lin),
                    kf(0.9, 52.75, 0.0, 0.0, Lin),
                    kf(1.0, 50.5, 0.0, 0.0, Lin),
                    kf(1.1, 42.75, 0.0, 0.0, Lin),
                    kf(1.3, 1.75, 0.0, 0.0, Lin),
                    kf(1.4, 7.0, 0.0, 0.0, Lin),
                    kf(1.8, 6.0, 0.0, 0.0, Lin),
                    kf(2.3, 5.0, 0.0, 0.0, Lin),
                    kf(2.6, 5.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.2, 0.0, 0.0, 0.0, Lin),
                    kf(0.3, 0.0, 0.0, 0.0, Lin),
                    kf(0.7, 0.0, 0.0, 0.0, Lin),
                    kf(0.8, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 15.0, Lin),
                    kf(1.0, 0.0, 0.0, 15.0, Lin),
                    kf(1.4, 0.0, 0.0, 15.0, Lin),
                    kf(1.6, 0.0, 0.0, 5.0, Lin),
                    kf(1.9, 0.0, 0.0, -23.75, Lin),
                    kf(2.2, 0.0, 0.0, -23.75, Lin),
                    kf(2.3, 0.0, 0.0, 12.5, Lin),
                    kf(2.4, 0.0, 0.0, 67.5, Lin),
                    kf(2.5, 0.0, 0.0, 45.0, Lin),
                    kf(2.6, 0.0, 0.0, 45.0, Lin),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.4, 0.0, 0.0, 0.0, Lin),
                    kf(2.5, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, -22.5, Lin),
                    kf(1.0, 0.0, 0.0, -22.5, Lin),
                    kf(1.4, 0.0, 0.0, -22.5, Lin),
                    kf(1.6, 0.0, 0.0, -7.5, Lin),
                    kf(1.9, 0.0, 0.0, 22.5, Lin),
                    kf(2.2, 0.0, 0.0, 22.5, Lin),
                    kf(2.3, 0.0, 0.0, -22.5, Lin),
                    kf(2.4, 0.0, 0.0, -55.0, Lin),
                    kf(2.5, 0.0, 0.0, -45.0, Lin),
                    kf(2.6, 0.0, 0.0, -45.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Pos,
                frames: &[
                    kf(2.3, 0.0, 0.0, 0.0, Lin),
                    kf(2.4, 0.0, 0.0, 0.0, Lin),
                    kf(2.5, 0.0, 0.0, 0.0, Lin),
                    kf(2.6, 0.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

static CAMEL_BABY_DASH: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 0.5,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 5.0, 0.0, 0.0, Lin), kf(0.5, 5.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, -2.8, 0.0, Lin)],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 67.5, 0.0, 0.0, Cat),
                    kf(0.125, 112.5, 0.0, 0.0, Cat),
                    kf(0.25, 67.5, 0.0, 0.0, Cat),
                    kf(0.375, 112.5, 0.0, 0.0, Cat),
                    kf(0.5, 67.5, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 5.0, 0.0, 0.0, Cat),
                    kf(0.125, 0.0, 0.0, 0.0, Cat),
                    kf(0.25, 5.0, 0.0, 0.0, Cat),
                    kf(0.375, 0.0, 0.0, 0.0, Cat),
                    kf(0.5, 5.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 1.0, Lin), kf(0.5, 0.0, 0.0, 1.0, Lin)],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 44.9727, 1.7675, -1.7683, Cat),
                    kf(0.125, -90.0, 0.0, 0.0, Cat),
                    kf(0.25, 44.9727, 1.7675, -1.7683, Cat),
                    kf(0.375, -90.0, 0.0, 0.0, Cat),
                    kf(0.5, 44.9727, 1.7675, -1.7683, Cat),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.05, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -90.0, 0.0, 0.0, Cat),
                    kf(0.125, 44.9727, -1.7675, 1.7683, Cat),
                    kf(0.25, -90.0, 0.0, 0.0, Cat),
                    kf(0.375, 44.9727, -1.7675, 1.7683, Cat),
                    kf(0.5, -90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, -0.05, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, 0.0, 0.0, Cat),
                    kf(0.125, -45.0, 0.0, 0.0, Cat),
                    kf(0.25, 90.0, 0.0, 0.0, Cat),
                    kf(0.375, -45.0, 0.0, 0.0, Cat),
                    kf(0.5, 90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, -0.05, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -45.0, 0.0, 0.0, Cat),
                    kf(0.125, 90.0, 0.0, 0.0, Cat),
                    kf(0.25, -45.0, 0.0, 0.0, Cat),
                    kf(0.375, 90.0, 0.0, 0.0, Cat),
                    kf(0.5, -45.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.05, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, -67.5, 0.0, Lin), kf(0.5, 0.0, -67.5, 0.0, Lin)],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 67.5, 0.0, Lin), kf(0.5, 0.0, 67.5, 0.0, Lin)],
            },
        ],
    }
};

static CAMEL_BABY_IDLE: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 4.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 5.0, 0.0, 0.0, Cat),
                    kf(1.0, 4.9811, 0.4352, -4.9811, Cat),
                    kf(3.0, 4.9872, -0.2942, 3.3674, Cat),
                    kf(4.0, 5.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(2.0, -2.5, 0.0, 0.0, Cat),
                    kf(4.0, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, -45.0, Cat),
                    kf(2.5, 0.0, 0.0, -45.0, Cat),
                    kf(2.625, 0.0, 0.0, 22.5, Cat),
                    kf(2.75, 0.0, 0.0, -45.0, Cat),
                    kf(2.875, 0.0, 0.0, 22.5, Cat),
                    kf(3.0, 0.0, 0.0, -45.0, Cat),
                    kf(4.0, 0.0, 0.0, -45.0, Cat),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 45.0, Cat),
                    kf(2.5, 0.0, 0.0, 45.0, Cat),
                    kf(2.625, 0.0, 0.0, -22.5, Cat),
                    kf(2.75, 0.0, 0.0, 45.0, Cat),
                    kf(2.875, 0.0, 0.0, -22.5, Cat),
                    kf(3.0, 0.0, 0.0, 45.0, Cat),
                    kf(4.0, 0.0, 0.0, 45.0, Cat),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, -0.1, 0.0, Lin)],
            },
        ],
    }
};

static CAMEL_BABY_SIT: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 2.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.4, 9.26, 0.0, 0.0, Lin),
                    kf(0.6, 18.15, 0.0, 0.0, Lin),
                    kf(0.9, 30.0, 0.0, 0.0, Cat),
                    kf(1.2, 21.14, 0.0, 0.0, Lin),
                    kf(1.3, 15.0, 0.0, 0.0, Lin),
                    kf(1.4, 2.5, 0.0, 0.0, Lin),
                    kf(1.6, 2.5, 0.0, 0.0, Lin),
                    kf(1.7, 2.5, 0.0, 0.0, Lin),
                    kf(2.0, 2.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -0.1, 0.0, Lin),
                    kf(0.2, 0.0, -1.5, 0.0, Lin),
                    kf(0.4, 0.0, -2.21, 0.04, Lin),
                    kf(0.6, 0.0, -2.21, 0.04, Lin),
                    kf(1.1, 0.0, -5.23, 0.33, Lin),
                    kf(1.2, 0.0, -6.06, 0.17, Lin),
                    kf(1.3, 0.0, -11.7, 0.0, Lin),
                    kf(1.4, 0.0, -13.35, 0.0, Lin),
                    kf(1.6, 0.0, -13.25, 0.0, Lin),
                    kf(1.7, 0.0, -13.25, 0.0, Lin),
                    kf(2.0, 0.0, -13.25, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, -2.5, 0.0, 0.0, Lin),
                    kf(0.7, -23.0, 0.0, 0.0, Lin),
                    kf(1.0, -30.0, 0.0, 0.0, Lin),
                    kf(1.1, -44.5, 0.0, 0.0, Lin),
                    kf(1.3, -73.25, 6.5, 0.0, Lin),
                    kf(1.4, -90.0, 10.0, 0.0, Lin),
                    kf(1.7, -90.0, 10.0, 0.0, Lin),
                    kf(2.0, -90.0, 10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.125, -0.1, 0.0, Lin),
                    kf(0.5, 0.125, -0.1, 0.4, Lin),
                    kf(0.6, 0.12, -0.15, 2.5, Lin),
                    kf(0.7, 0.12, -0.6, 4.6, Lin),
                    kf(0.9, 0.12, -0.87, 5.97, Lin),
                    kf(1.0, 0.125, -1.0, 6.9, Lin),
                    kf(1.1, 0.325, -2.6, 7.6, Lin),
                    kf(1.3, -0.28, -7.45, 8.06, Lin),
                    kf(1.4, 0.1, -11.0, 6.0, Lin),
                    kf(1.7, 0.1, -11.0, 6.0, Lin),
                    kf(2.0, 0.1, -11.0, 6.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, -2.5, 0.0, 0.0, Lin),
                    kf(0.7, -23.0, 0.0, 0.0, Lin),
                    kf(1.0, -30.0, 0.0, 0.0, Lin),
                    kf(1.1, -45.5, 0.0, 0.0, Lin),
                    kf(1.3, -73.5, -6.5, 0.0, Lin),
                    kf(1.4, -90.0, -10.0, 0.0, Lin),
                    kf(1.7, -90.0, -10.0, 0.0, Lin),
                    kf(2.0, -90.0, -10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.125, 0.0, 0.0, Lin),
                    kf(0.5, -0.125, 0.0, 0.0, Lin),
                    kf(0.6, -0.13, -0.18, 2.35, Lin),
                    kf(0.7, -0.13, -0.57, 4.7, Lin),
                    kf(0.9, -0.13, -0.86, 6.07, Lin),
                    kf(1.0, -0.125, -1.0, 6.8, Lin),
                    kf(1.1, -0.22, -2.7, 7.8, Lin),
                    kf(1.3, 0.19, -7.5, 8.01, Lin),
                    kf(1.4, 0.0, -11.0, 6.0, Lin),
                    kf(1.7, 0.0, -10.9, 6.0, Lin),
                    kf(2.0, 0.0, -11.0, 6.0, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(0.9, -10.0, 0.0, 0.0, Lin),
                    kf(1.1, -31.47, -0.45, 1.29, Lin),
                    kf(1.2, -49.78, -10.29, -1.15, Lin),
                    kf(1.3, -79.21, -13.72, -1.53, Lin),
                    kf(1.4, -90.0, -11.88, -0.54, Lin),
                    kf(2.0, -90.0, -11.88, -0.54, Lin),
                ],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -0.1, 0.0, 0.0, Lin),
                    kf(0.5, -0.1, 0.0, 0.0, Lin),
                    kf(0.9, -0.1, 0.0, 1.0, Lin),
                    kf(1.1, 0.56, -3.49, 2.18, Lin),
                    kf(1.3, 1.22, -8.72, 3.0, Lin),
                    kf(1.4, 1.4, -10.95, 1.95, Lin),
                    kf(2.0, 1.4, -10.95, 1.95, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(0.9, -10.0, 0.0, 0.0, Lin),
                    kf(1.1, -31.13, 0.56, -1.3, Lin),
                    kf(1.2, -49.8, 10.3, 1.15, Lin),
                    kf(1.3, -79.21, 13.72, 1.53, Lin),
                    kf(1.4, -90.0, 11.89, 0.54, Lin),
                    kf(2.0, -90.0, 11.89, 0.54, Lin),
                ],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.1, 0.0, 0.0, Lin),
                    kf(0.5, 0.1, 0.0, 0.0, Lin),
                    kf(0.9, 0.1, 0.0, 1.0, Lin),
                    kf(1.1, 0.2, -0.75, 1.5, Lin),
                    kf(1.2, -0.51, -3.49, 2.18, Lin),
                    kf(1.3, -1.22, -8.72, 3.1, Lin),
                    kf(1.4, -1.33, -11.0, 1.95, Lin),
                    kf(2.0, -1.33, -11.0, 1.95, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1, 0.0, 0.0, 0.0, Lin),
                    kf(0.4, -20.42, 0.0, 0.0, Lin),
                    kf(0.9, -31.25, 0.0, 0.0, Lin),
                    kf(1.1, -26.5, 0.0, 0.0, Lin),
                    kf(1.2, -19.25, 0.0, 0.0, Lin),
                    kf(1.3, -14.5, 0.0, 0.0, Lin),
                    kf(1.4, -4.75, 0.0, 0.0, Lin),
                    kf(1.6, -4.75, 0.0, 0.0, Lin),
                    kf(2.0, -4.75, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1, 0.0, 0.0, 0.0, Lin),
                    kf(0.4, 0.0, 0.38, 0.44, Lin),
                    kf(0.9, 0.0, 0.35, 0.88, Lin),
                    kf(1.1, 0.0, -0.3, 1.21, Lin),
                    kf(1.3, 0.0, -0.3, 1.22, Lin),
                    kf(1.6, 0.0, 0.0, 1.22, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 5.0, 0.0, 0.0, Lin),
                    kf(0.9, 5.0, 0.0, 0.0, Lin),
                    kf(1.2, 25.0, 0.0, 0.0, Lin),
                    kf(1.4, 52.5, 0.0, 0.0, Lin),
                    kf(1.6, 62.5, 0.0, 0.0, Lin),
                    kf(1.8, 52.5, 0.0, 0.0, Lin),
                    kf(2.0, 52.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Pos,
                frames: &[
                    kf(1.4, 0.0, 0.0, 0.0, Lin),
                    kf(1.8, 0.0, 0.0, 0.0, Lin),
                    kf(2.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, -45.0, Lin),
                    kf(1.2, 0.0, 0.0, -45.0, Lin),
                    kf(1.3, 0.0, 0.0, -62.5, Lin),
                    kf(1.4, 0.0, 0.0, -45.0, Lin),
                    kf(1.5, 0.0, 0.0, 20.0, Lin),
                    kf(1.6, 0.0, 0.0, -22.5, Lin),
                    kf(2.0, 0.0, 0.0, -22.5, Lin),
                ],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Pos,
                frames: &[kf(1.2, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 45.0, Lin),
                    kf(1.2, 0.0, 0.0, 45.0, Lin),
                    kf(1.3, 0.0, 0.0, 60.0, Lin),
                    kf(1.4, 0.0, 0.0, 45.0, Lin),
                    kf(1.5, 0.0, 0.0, -20.0, Lin),
                    kf(1.6, 0.0, 0.0, 15.0, Lin),
                    kf(2.0, 0.0, 0.0, 15.0, Lin),
                ],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Pos,
                frames: &[kf(1.2, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

static CAMEL_BABY_SIT_POSE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 2.5, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, -13.25, 0.0, Lin)],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -90.0, 10.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_front_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.1, -11.0, 6.0, Lin)],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -90.0, -10.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_front_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, -11.0, 6.0, Lin)],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -90.0, -11.88, -0.54, Lin)],
            },
            KfChannel {
                part: "left_hind_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 1.4, -10.95, 1.95, Lin)],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -90.0, 11.89, 0.54, Lin)],
            },
            KfChannel {
                part: "right_hind_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, -1.33, -11.0, 1.95, Lin)],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -4.75, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 1.22, Lin)],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 52.5, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "tail",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, -22.5, Lin)],
            },
            KfChannel {
                part: "left_ear",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 15.0, Lin)],
            },
            KfChannel {
                part: "right_ear",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "root",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "root",
                target: KfTarget::Scale,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

#[cfg(test)]
mod tests {
    use super::*;
    use crate::renderer::entity_model::assert_kf_tables;

    /// `KeyframeAnimation.bake` throws on a channel naming a part the model
    /// lacks; every table must resolve against its own mesh.
    #[test]
    fn every_channel_names_a_part_of_its_mesh() {
        for (models, t) in [
            (vec![bake_camel_model(), bake_camel_saddle_model()], &ADULT),
            (vec![bake_baby_camel_model()], &BABY),
        ] {
            for model in models {
                for anim in [t.walk, t.sit, t.sit_pose, t.stand_up, t.idle, t.dash] {
                    for ch in anim.channels {
                        part_index(&model.parts, ch.part);
                    }
                }
            }
        }
    }

    #[test]
    fn tables_match_the_decompiled_definitions() {
        assert_kf_tables(&[
            (&CAMEL_WALK, 1.5, true, 13, 51),
            (&CAMEL_SIT, 2.0, false, 12, 58),
            (&CAMEL_SIT_POSE, 1.0, false, 12, 24),
            (&CAMEL_STANDUP, 2.6, false, 12, 75),
            (&CAMEL_DASH, 0.5, true, 9, 36),
            (&CAMEL_IDLE, 4.0, false, 4, 17),
            (&CAMEL_BABY_WALK, 1.5, true, 15, 58),
            (&CAMEL_BABY_STANDUP, 2.6, true, 18, 187),
            (&CAMEL_BABY_DASH, 0.5, true, 15, 43),
            (&CAMEL_BABY_IDLE, 4.0, true, 5, 22),
            (&CAMEL_BABY_SIT, 2.0, true, 18, 135),
            (&CAMEL_BABY_SIT_POSE, 0.0, true, 20, 20),
        ]);
    }

    #[test]
    fn reins_show_only_while_ridden() {
        let model = bake_camel_saddle_model();
        let reins = part_index(&model.parts, "reins");
        let hidden = |is_ridden| {
            compute_camel_anim(
                &model,
                0.0,
                0.0,
                0.0,
                0.0,
                false,
                is_ridden,
                &Default::default(),
            )
            .scale
            .contains(&(reins, Vec3::ZERO))
        };
        assert!(hidden(false));
        assert!(!hidden(true));
    }

    /// `CamelModel.applyHeadRotation`: the look clamps, then the dash
    /// cooldown lowers the head up to 70 degrees.
    #[test]
    fn jump_cooldown_lowers_the_head() {
        let model = bake_camel_model();
        let pitch = |look_x, look_y, jump_cooldown| {
            let a = CamelAnims {
                jump_cooldown,
                ..Default::default()
            };
            compute_camel_anim(&model, look_x, look_y, 0.0, 0.0, false, false, &a)
                .rotation_of(&model, "head")
        };
        assert_eq!(pitch(90.0, 90.0, 0.0), head_rotation(45.0, 30.0));
        assert_eq!(pitch(45.0, 0.0, 55.0), head_rotation(70.0, 0.0));
        assert_eq!(pitch(-90.0, 0.0, 55.0), head_rotation(20.0, 0.0));
    }
}
