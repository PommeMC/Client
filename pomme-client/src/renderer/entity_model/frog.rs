//! Frog: `FrogModel` mesh, `FrogModel.setupAnim`, and the `FrogAnimation`
//! keyframe tables (converted mechanically from the decompiled definitions).

use glam::Vec3;

use super::{
    BakedEntityModel, KfAnim, KfChannel, KfDeltas, KfTarget, Kfi, PartAnim, apply_kf_anim,
    apply_kf_walk, bake_model, deformed, kf, part_index, vbox, vpart,
};

/// Vanilla `FrogModel.createBodyLayer`, 48x48.
pub fn bake_frog_model() -> BakedEntityModel {
    let arm = |name: &str, x: f32, uv: (i32, i32)| {
        vpart(
            name,
            Some(1),
            Vec3::new(x, -1.0, -6.5),
            vec![vbox(uv, (-1.0, 0.0, -1.0), (2.0, 3.0, 3.0))],
        )
    };
    let hand = |name: &str, parent: usize, z: f32, uv: (i32, i32), origin_z: f32| {
        vpart(
            name,
            Some(parent),
            Vec3::new(0.0, 3.0, z),
            vec![vbox(uv, (-4.0, 0.01, origin_z), (8.0, 0.0, 8.0))],
        )
    };
    let leg = |name: &str, x: f32, uv: (i32, i32), origin_x: f32| {
        vpart(
            name,
            Some(0),
            Vec3::new(x, -3.0, 4.0),
            vec![vbox(uv, (origin_x, 0.0, -2.0), (3.0, 3.0, 4.0))],
        )
    };
    let foot = |name: &str, parent: usize, x: f32, uv: (i32, i32)| {
        vpart(
            name,
            Some(parent),
            Vec3::new(x, 3.0, 0.0),
            vec![vbox(uv, (-4.0, 0.01, -4.0), (8.0, 0.0, 8.0))],
        )
    };
    let eye = |name: &str, x: f32, uv: (i32, i32)| {
        vpart(
            name,
            Some(3),
            Vec3::new(x, -3.0, -6.5),
            vec![vbox(uv, (-1.5, -1.0, -1.5), (3.0, 2.0, 3.0))],
        )
    };
    let parts = vec![
        vpart("root", None, Vec3::new(0.0, 24.0, 0.0), vec![]),
        vpart(
            "body",
            Some(0),
            Vec3::new(0.0, -2.0, 4.0),
            vec![
                vbox((3, 1), (-3.5, -2.0, -8.0), (7.0, 3.0, 9.0)),
                vbox((23, 22), (-3.5, -1.0, -8.0), (7.0, 0.0, 9.0)),
            ],
        ),
        vpart(
            "head",
            Some(1),
            Vec3::new(0.0, -2.0, -1.0),
            vec![
                vbox((23, 13), (-3.5, -1.0, -7.0), (7.0, 0.0, 9.0)),
                vbox((0, 13), (-3.5, -2.0, -7.0), (7.0, 3.0, 9.0)),
            ],
        ),
        vpart("eyes", Some(2), Vec3::new(-0.5, 0.0, 2.0), vec![]),
        eye("right_eye", -1.5, (0, 0)),
        eye("left_eye", 2.5, (0, 5)),
        vpart(
            "croaking_body",
            Some(1),
            Vec3::new(0.0, -1.0, -5.0),
            vec![deformed(
                vbox((26, 5), (-3.5, -0.1, -2.9), (7.0, 2.0, 3.0)),
                -0.1,
            )],
        ),
        vpart(
            "tongue",
            Some(1),
            Vec3::new(0.0, -1.01, 1.0),
            vec![vbox((17, 13), (-2.0, 0.0, -7.1), (4.0, 0.0, 7.0))],
        ),
        arm("left_arm", 4.0, (0, 32)),
        hand("left_hand", 8, -1.0, (18, 40), -4.0),
        arm("right_arm", -4.0, (0, 38)),
        hand("right_hand", 10, 0.0, (2, 40), -5.0),
        leg("left_leg", 3.5, (14, 25), -1.0),
        foot("left_foot", 12, 2.0, (2, 32)),
        leg("right_leg", -3.5, (0, 25), -2.0),
        foot("right_foot", 14, -2.0, (18, 32)),
    ];
    bake_model(parts, 48, 48)
}

/// `FrogRenderer.extractRenderState`: the clocks (seconds since each
/// `AnimationState` started, `None` while stopped) and the swim flag.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrogAnims {
    pub swimming: bool,
    pub jump: Option<f32>,
    pub croak: Option<f32>,
    pub tongue: Option<f32>,
    pub swim_idle: Option<f32>,
}

/// Vanilla `FrogModel.setupAnim`. The croaking body is hidden unless the
/// croak runs, which collapses it to a zero scale.
pub fn compute_frog_anim(
    model: &BakedEntityModel,
    walk_pos: f32,
    walk_speed: f32,
    a: &FrogAnims,
) -> PartAnim {
    let mut d = KfDeltas::new(model);
    apply_kf_anim(&FROG_JUMP, model, a.jump, &mut d);
    apply_kf_anim(&FROG_CROAK, model, a.croak, &mut d);
    apply_kf_anim(&FROG_TONGUE, model, a.tongue, &mut d);
    if a.swimming {
        apply_kf_walk(&FROG_SWIM, model, walk_pos, walk_speed, 1.0, 2.5, &mut d);
    } else {
        apply_kf_walk(&FROG_WALK, model, walk_pos, walk_speed, 1.5, 2.5, &mut d);
    }
    apply_kf_anim(&FROG_IDLE_WATER, model, a.swim_idle, &mut d);
    let mut anim = d.emit(model);
    if a.croak.is_none() {
        anim.scale
            .push((part_index(&model.parts, "croaking_body"), Vec3::ZERO));
    }
    anim
}

static FROG_CROAK: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 3.0,
        looping: false,
        channels: &[
            KfChannel {
                part: "croaking_body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.375, 0.0, 0.0, 0.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, 1.0, 0.0, Lin),
                    kf(2.9583, 0.0, 1.0, 0.0, Lin),
                    kf(3.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "croaking_body",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, -1.0, -1.0, -1.0, Lin),
                    kf(0.375, -1.0, -1.0, -1.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, 0.0, 0.0, Lin),
                    kf(0.5417, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(0.625, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                    kf(2.25, 0.0, 0.0, 0.0, Lin),
                    kf(2.3333, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(2.4167, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(2.5, 0.0, 0.0, 0.0, Lin),
                    kf(2.5833, 0.0, 0.0, 0.0, Lin),
                    kf(2.6667, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(2.875, 0.29999995, 1.0999999, 0.6, Lin),
                    kf(2.9583, 0.0, 0.0, 0.0, Lin),
                    kf(3.0, -1.0, -1.0, -1.0, Lin),
                ],
            },
        ],
    }
};

static FROG_WALK: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 1.25,
        looping: true,
        channels: &[
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, -5.0, 0.0, Lin),
                    kf(0.2917, 7.5, -2.67, -7.5, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7917, 22.5, 0.0, 0.0, Lin),
                    kf(1.125, -45.0, 0.0, 0.0, Lin),
                    kf(1.25, 0.0, -5.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.1, -2.0, Lin),
                    kf(0.2917, -0.5, -0.25, -0.13, Lin),
                    kf(0.625, -0.5, 0.1, 2.0, Lin),
                    kf(0.9583, 0.5, 1.0, -0.11, Lin),
                    kf(1.25, 0.0, 0.1, -2.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 22.5, 0.0, 0.0, Lin),
                    kf(0.4583, -45.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 5.0, 0.0, Lin),
                    kf(0.9583, 7.5, 2.33, 7.5, Lin),
                    kf(1.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.5, 0.1, 2.0, Lin),
                    kf(0.2917, -0.5, 1.0, 0.12, Lin),
                    kf(0.625, 0.0, 0.1, -2.0, Lin),
                    kf(0.9583, 0.5, -0.25, -0.13, Lin),
                    kf(1.25, 0.5, 0.1, 2.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.2917, 45.0, 0.0, 0.0, Lin),
                    kf(0.625, -45.0, 0.0, 0.0, Lin),
                    kf(0.7917, 0.0, 0.0, 0.0, Lin),
                    kf(1.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.1, 1.2, Lin),
                    kf(0.1667, 0.0, 0.1, 2.0, Lin),
                    kf(0.4583, 0.0, 2.0, 1.06, Lin),
                    kf(0.7917, 0.0, 0.1, -1.0, Lin),
                    kf(1.25, 0.0, 0.1, 1.2, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -33.75, 0.0, 0.0, Lin),
                    kf(0.0417, -45.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.7917, 0.0, 0.0, 0.0, Lin),
                    kf(0.9583, 45.0, 0.0, 0.0, Lin),
                    kf(1.25, -33.75, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 1.14, 0.11, Lin),
                    kf(0.1667, 0.0, 0.1, -1.0, Lin),
                    kf(0.7917, 0.0, 0.1, 2.0, Lin),
                    kf(1.125, 0.0, 2.0, 0.95, Lin),
                    kf(1.25, 0.0, 1.14, 0.11, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 5.0, 0.0, Lin),
                    kf(0.2917, -7.5, 0.33, 7.5, Lin),
                    kf(0.625, 0.0, -5.0, 0.0, Lin),
                    kf(0.9583, -7.5, 0.33, -7.5, Lin),
                    kf(1.25, 0.0, 5.0, 0.0, Lin),
                ],
            },
        ],
    }
};

static FROG_JUMP: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.5,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[kf(0.0, -22.5, 0.0, 0.0, Lin), kf(0.5, -22.5, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -56.14, 0.0, 0.0, Lin),
                    kf(0.5, -56.14, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 1.0, 0.0, Lin), kf(0.5, 0.0, 1.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -56.14, 0.0, 0.0, Lin),
                    kf(0.5, -56.14, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 1.0, 0.0, Lin), kf(0.5, 0.0, 1.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 45.0, 0.0, 0.0, Lin), kf(0.5, 45.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 45.0, 0.0, 0.0, Lin), kf(0.5, 45.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

static FROG_TONGUE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.5,
        looping: false,
        channels: &[
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, -60.0, 0.0, 0.0, Lin),
                    kf(0.4167, -60.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.017453292, 0.017453292, 0.017453292, Lin),
                    kf(0.0833, 0.017418386, 0.017453292, 0.017453292, Lin),
                    kf(0.4167, 0.017418386, 0.017453292, 0.017453292, Lin),
                    kf(0.5, 0.017453292, 0.017453292, 0.017453292, Lin),
                ],
            },
            KfChannel {
                part: "tongue",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.4167, -18.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "tongue",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, -0.5, 0.0, 4.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

static FROG_SWIM: KfAnim = {
    use Kfi::Cat;
    KfAnim {
        length: 1.04167,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(0.3333, 10.0, 0.0, 0.0, Cat),
                    kf(0.6667, -10.0, 0.0, 0.0, Cat),
                    kf(1.0417, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, 22.5, 0.0, Cat),
                    kf(0.4583, 45.0, 22.5, 0.0, Cat),
                    kf(0.6667, -22.5, -22.5, -22.5, Cat),
                    kf(0.875, -45.0, -22.5, 0.0, Cat),
                    kf(0.9583, 22.5, 0.0, 22.5, Cat),
                    kf(1.0417, 90.0, 22.5, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -0.64, 2.0, Cat),
                    kf(0.4583, 0.0, -0.64, 0.0, Cat),
                    kf(0.6667, 0.0, 0.0, 0.0, Cat),
                    kf(0.875, 0.0, -0.27, -1.14, Cat),
                    kf(0.9583, 0.0, -1.45, 0.43, Cat),
                    kf(1.0417, 0.0, -0.64, 2.0, Cat),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, -22.5, 0.0, Cat),
                    kf(0.4583, 45.0, -22.5, 0.0, Cat),
                    kf(0.6667, -22.5, 22.5, 22.5, Cat),
                    kf(0.875, -45.0, 22.5, 0.0, Cat),
                    kf(0.9583, 22.5, 0.0, -22.5, Cat),
                    kf(1.0417, 90.0, -22.5, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -0.64, 2.0, Cat),
                    kf(0.4583, 0.0, -0.64, 0.0, Cat),
                    kf(0.6667, 0.0, 0.0, 0.0, Cat),
                    kf(0.875, 0.0, -0.27, -1.14, Cat),
                    kf(0.9583, 0.0, -1.45, 0.43, Cat),
                    kf(1.0417, 0.0, -0.64, 2.0, Cat),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, 0.0, 0.0, Cat),
                    kf(0.25, 90.0, 0.0, 0.0, Cat),
                    kf(0.4583, 67.5, -45.0, 0.0, Cat),
                    kf(0.7917, 90.0, 45.0, 0.0, Cat),
                    kf(0.9583, 90.0, 0.0, 0.0, Cat),
                    kf(1.0417, 90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -2.5, 0.0, 1.0, Cat),
                    kf(0.25, -2.0, 0.0, 1.0, Cat),
                    kf(0.4583, 1.0, -2.0, -1.0, Cat),
                    kf(0.7917, 0.58, 0.0, -2.83, Cat),
                    kf(0.9583, -2.5, 0.0, 1.0, Cat),
                    kf(1.0417, -2.5, 0.0, 1.0, Cat),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 90.0, 0.0, 0.0, Cat),
                    kf(0.25, 90.0, 0.0, 0.0, Cat),
                    kf(0.4583, 67.5, 45.0, 0.0, Cat),
                    kf(0.7917, 90.0, -45.0, 0.0, Cat),
                    kf(0.9583, 90.0, 0.0, 0.0, Cat),
                    kf(1.0417, 90.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 2.5, 0.0, 1.0, Cat),
                    kf(0.25, 2.0, 0.0, 1.0, Cat),
                    kf(0.4583, -1.0, -2.0, -1.0, Cat),
                    kf(0.7917, -0.58, 0.0, -2.83, Cat),
                    kf(0.9583, 2.5, 0.0, 1.0, Cat),
                    kf(1.0417, 2.5, 0.0, 1.0, Cat),
                ],
            },
        ],
    }
};

static FROG_IDLE_WATER: KfAnim = {
    use Kfi::Cat;
    KfAnim {
        length: 3.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(1.625, -10.0, 0.0, 0.0, Cat),
                    kf(3.0, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, -22.5, Cat),
                    kf(2.2083, 0.0, 0.0, -45.0, Cat),
                    kf(3.0, 0.0, 0.0, -22.5, Cat),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, -1.0, 0.0, 0.0, Cat),
                    kf(2.2083, -1.0, -0.5, 0.0, Cat),
                    kf(3.0, -1.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 22.5, Cat),
                    kf(2.2083, 0.0, 0.0, 45.0, Cat),
                    kf(3.0, 0.0, 0.0, 22.5, Cat),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 1.0, 0.0, 0.0, Cat),
                    kf(2.2083, 1.0, -0.5, 0.0, Cat),
                    kf(3.0, 1.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, -22.5, 0.0, Cat),
                    kf(1.0, 22.5, -22.5, -45.0, Cat),
                    kf(3.0, 22.5, -22.5, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 1.0, Cat),
                    kf(1.0, 0.0, -1.0, 1.0, Cat),
                    kf(3.0, 0.0, 0.0, 1.0, Cat),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 22.5, 0.0, Cat),
                    kf(1.0, 22.5, 22.5, 45.0, Cat),
                    kf(3.0, 22.5, 22.5, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 1.0, Cat),
                    kf(1.0, 0.0, -1.0, 1.0, Cat),
                    kf(3.0, 0.0, 0.0, 1.0, Cat),
                ],
            },
        ],
    }
};

#[cfg(test)]
mod tests {
    use super::super::assert_kf_tables;
    use super::*;

    #[test]
    fn tables_match_the_vanilla_definitions() {
        assert_kf_tables(&[
            (&FROG_CROAK, 3.0, false, 2, 22),
            (&FROG_WALK, 1.25, true, 9, 49),
            (&FROG_JUMP, 0.5, false, 10, 20),
            (&FROG_TONGUE, 0.5, false, 4, 15),
            (&FROG_SWIM, 1.04167, true, 9, 52),
            (&FROG_IDLE_WATER, 3.0, true, 9, 27),
        ]);
    }

    #[test]
    fn every_channel_names_a_part_of_the_mesh() {
        let model = bake_frog_model();
        for anim in [
            &FROG_CROAK,
            &FROG_WALK,
            &FROG_JUMP,
            &FROG_TONGUE,
            &FROG_SWIM,
            &FROG_IDLE_WATER,
        ] {
            for ch in anim.channels {
                part_index(&model.parts, ch.part);
            }
        }
    }

    #[test]
    fn the_croaking_body_shows_only_while_croaking() {
        let model = bake_frog_model();
        let body = part_index(&model.parts, "croaking_body");
        let scale = |croak| {
            let anims = FrogAnims {
                croak,
                ..Default::default()
            };
            compute_frog_anim(&model, 0.0, 0.0, &anims)
                .scale
                .into_iter()
                .find(|&(i, _)| i == body)
                .map(|(_, s)| s)
        };
        assert_eq!(scale(None), Some(Vec3::ZERO));
        let shown = scale(Some(0.6)).expect("the croak scales the body");
        assert!((shown - Vec3::new(1.3, 2.1, 1.6)).abs().max_element() < 1e-4);
    }
}
