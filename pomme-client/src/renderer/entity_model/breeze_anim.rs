//! `BreezeAnimation` keyframe tables, converted mechanically from the
//! decompiled definitions (`scaleVec` values stored as `v - 1`).

use super::{KfAnim, KfChannel, KfTarget, Kfi, kf};

pub(super) static BREEZE_IDLE: KfAnim = {
    use Kfi::{Cat, Lin};
    KfAnim {
        length: 2.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.5, 0.0, 0.0, Lin),
                    kf(0.25, 0.5, 0.0, -0.5, Lin),
                    kf(0.75, -0.5, 0.0, -0.5, Lin),
                    kf(1.25, -0.5, 0.0, 0.5, Lin),
                    kf(1.75, 0.5, 0.0, 0.5, Lin),
                    kf(2.0, 0.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.5, 0.0, -0.5, Lin),
                    kf(0.5, -0.5, 0.0, -0.5, Lin),
                    kf(1.0, -0.5, 0.0, 0.5, Lin),
                    kf(1.5, 0.5, 0.0, 0.5, Lin),
                    kf(2.0, 0.5, 0.0, -0.5, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Cat),
                    kf(1.0, 0.0, 1.0, 0.0, Cat),
                    kf(2.0, 0.0, 0.0, 0.0, Cat),
                ],
            },
            KfChannel {
                part: "rods",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(2.0, 0.0, 1080.0, 0.0, Lin)],
            },
            KfChannel {
                part: "rods",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, -1.0, 0.0, Lin),
                    kf(2.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};

pub(super) static BREEZE_SHOOT: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 1.125,
        looping: false,
        channels: &[
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, -12.5, 0.0, 0.0, Lin),
                    kf(0.75, -12.5, 0.0, 0.0, Lin),
                    kf(0.9167, 5.0, 0.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, -2.0, 0.0, Lin),
                    kf(0.7917, 0.0, -1.0, 2.0, Lin),
                    kf(0.9583, 0.0, -1.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_bottom",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 12.5, 0.0, 0.0, Lin),
                    kf(0.75, 12.5, 0.0, 0.0, Lin),
                    kf(0.9167, -10.0, 0.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 5.0, Lin),
                    kf(0.75, 0.0, 0.0, 6.0, Lin),
                    kf(0.9167, 0.0, 0.0, -2.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 15.0, 0.0, 0.0, Lin),
                    kf(0.75, 15.0, 0.0, 0.0, Lin),
                    kf(0.9167, -10.0, 0.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 3.0, Lin),
                    kf(0.8333, 0.0, 0.0, 4.0, Lin),
                    kf(0.9583, 0.0, 0.0, -2.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 12.5, 0.0, 0.0, Lin),
                    kf(0.75, 12.5, 0.0, 0.0, Lin),
                    kf(0.9167, -2.5, 0.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 3.0, 5.0, Lin),
                    kf(0.8333, 0.0, 3.0, 6.0, Lin),
                    kf(0.9583, 0.0, 3.0, -1.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "rods",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(1.0, 0.0, 360.0, 0.0, Lin)],
            },
        ],
    }
};

pub(super) static BREEZE_JUMP: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.5,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -10.0, 0.0, Lin),
                    kf(0.125, 0.0, 11.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 22.5, 0.0, 0.0, Lin),
                    kf(0.2083, -19.25, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_body",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.3, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_bottom",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 90.0, 0.0, Lin), kf(0.5, 0.0, 360.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_bottom",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.125, 0.0, 0.1, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 180.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -6.0, 0.0, Lin),
                    kf(0.125, 0.0, 2.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 90.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, -5.0, 0.0, Lin),
                    kf(0.125, 0.0, 2.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "rods",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.5, 0.0, 360.0, 0.0, Lin)],
            },
        ],
    }
};

pub(super) static BREEZE_INHALE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 2.0,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, -10.0, 0.0, Lin),
                    kf(0.625, 0.0, -10.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 22.5, 0.0, 0.0, Lin),
                    kf(0.625, 22.5, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_body",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_bottom",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.625, 0.0, 90.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_bottom",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.625, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, -6.0, 0.0, Lin),
                    kf(0.625, 0.0, -6.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.625, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, -5.0, 0.0, Lin),
                    kf(0.625, 0.0, -5.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "rods",
                target: KfTarget::Rot,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.625, 0.0, 360.0, 0.0, Lin)],
            },
        ],
    }
};

pub(super) static BREEZE_SLIDE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.2,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2, 0.0, 0.0, -6.0, Lin)],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2, 0.0, 0.0, -3.0, Lin)],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2, 0.0, 0.0, -2.0, Lin)],
            },
        ],
    }
};

pub(super) static BREEZE_SLIDE_BACK: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.1,
        looping: false,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, -6.0, Lin), kf(0.1, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_mid",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, -3.0, Lin), kf(0.1, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "wind_top",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, -2.0, Lin), kf(0.1, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

#[cfg(test)]
mod tests {
    use super::super::assert_kf_tables;
    use super::*;

    /// Lengths, looping and channel/keyframe counts match the definitions.
    #[test]
    fn tables_match_the_definitions() {
        assert_kf_tables(&[
            (&BREEZE_IDLE, 2.0, true, 5, 19),
            (&BREEZE_SHOOT, 1.125, false, 10, 43),
            (&BREEZE_JUMP, 0.5, false, 10, 26),
            (&BREEZE_INHALE, 2.0, false, 10, 26),
            (&BREEZE_SLIDE, 0.2, false, 3, 6),
            (&BREEZE_SLIDE_BACK, 0.1, false, 3, 6),
        ]);
    }
}
