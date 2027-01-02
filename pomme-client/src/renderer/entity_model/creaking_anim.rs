//! `CreakingAnimation` keyframe tables, converted mechanically from the
//! decompiled definitions (`scaleVec` values stored as `v - 1`).

// Vanilla's literals are kept verbatim, not swapped for `consts`.
#![allow(clippy::approx_constant)]

use super::{KfAnim, KfChannel, KfTarget, Kfi, kf};

pub(super) static CREAKING_WALK: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 1.125,
        looping: true,
        channels: &[
            KfChannel {
                part: "upper_body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 26.8802, -23.399, -9.0616, Lin),
                    kf(0.125, -2.2093, 5.9119, 0.0675, Lin),
                    kf(0.5417, 23.0778, 14.2906, 4.6066, Lin),
                    kf(0.7083, -10.0, 0.0, 0.0, Lin),
                    kf(0.875, 7.5, 0.0, 0.0, Lin),
                    kf(1.125, 26.8802, -23.399, -9.0616, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0417, -17.5, -62.5, 0.0, Lin),
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, 15.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.0417, 0.0, 0.0, 0.0, Lin),
                    kf(1.0833, -37.1532, 81.1131, -28.3621, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 12.5, 0.0, 0.0, Lin),
                    kf(0.25, -32.0, 0.0, 0.0, Lin),
                    kf(0.875, 12.0, 0.0, 0.0, Lin),
                    kf(1.125, -15.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, -15.0, 0.0, 0.0, Lin),
                    kf(0.125, 10.0, 0.0, 0.0, Lin),
                    kf(0.5417, -25.0, 0.0, 0.0, Lin),
                    kf(0.75, -9.0923, 0.0, 0.0, Lin),
                    kf(0.7917, -15.137, -66.7758, 13.9603, Lin),
                    kf(0.8333, -9.0923, 0.0, 0.0, Lin),
                    kf(1.0, 10.0, 0.0, 0.0, Lin),
                    kf(1.125, -15.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 30.0, 0.0, 0.0, Lin),
                    kf(0.375, 49.8924, -3.8282, 3.2187, Lin),
                    kf(0.5, 17.5, 0.0, 0.0, Lin),
                    kf(0.625, -56.5613, -12.2403, -8.7374, Lin),
                    kf(0.9167, 0.0, 0.0, 0.0, Lin),
                    kf(1.125, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 2.0, Lin),
                    kf(0.25, 0.0, 0.1846, 0.5979, Lin),
                    kf(0.375, 0.0, -0.0665, -2.2177, Lin),
                    kf(0.5, 0.0, 1.3563, -4.3474, Lin),
                    kf(0.625, 0.0, 0.1047, -1.6556, Lin),
                    kf(0.9167, 0.0, 0.0, -1.0, Lin),
                    kf(1.125, 0.0, 0.0, 2.0, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 25.5305, 11.3125, 5.3525, Lin),
                    kf(0.125, -49.5628, 7.3556, 6.7933, Lin),
                    kf(0.25, 0.0, 0.0, 0.0, Lin),
                    kf(0.4583, 0.0, 0.0, 0.0, Lin),
                    kf(0.9167, 30.0, 0.0, 0.0, Lin),
                    kf(1.0417, 55.0, 0.0, 0.0, Lin),
                    kf(1.125, 25.5305, 11.3125, 5.3525, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.9674, -3.6578, Lin),
                    kf(0.125, 0.0, -0.2979, -0.9411, Lin),
                    kf(0.25, 0.0, -0.3, -0.94, Lin),
                    kf(0.4583, 0.0, -0.3, 1.06, Lin),
                    kf(1.125, 0.0, 0.9674, -3.6578, Lin),
                ],
            },
        ],
    }
};

pub(super) static CREAKING_ATTACK: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.7083,
        looping: true,
        channels: &[
            KfChannel {
                part: "upper_body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 45.0, 0.0, Lin),
                    kf(0.1667, -115.0, 67.5, -90.0, Lin),
                    kf(0.375, 67.5, 0.0, 0.0, Lin),
                    kf(0.5417, 0.0, 45.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.2917, 0.0, -2.7716, -1.1481, Lin),
                    kf(0.375, 0.0, 0.0, 0.0, Lin),
                    kf(0.5417, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_body",
                target: KfTarget::Scale,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.7083, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, -45.0, 0.0, Lin),
                    kf(0.25, -11.25, -45.0, 0.0, Lin),
                    kf(0.2917, -117.3939, 76.6331, -130.1483, Lin),
                    kf(0.4167, -45.0, -45.0, 0.0, Lin),
                    kf(0.5, 60.0, -45.0, 0.0, Lin),
                    kf(0.5833, 60.0, -45.0, 0.0, Lin),
                    kf(0.625, 0.0, -45.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.3827, 0.5133, -0.7682, Lin),
                    kf(0.5833, 0.3827, 0.5133, -0.7682, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.4167, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.3, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 7.5, 0.0, 0.0, Lin),
                    kf(0.4583, 55.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, -2.0, Lin),
                    kf(0.625, 0.0, 0.0, -2.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 45.0, 0.0, Lin),
                    kf(0.625, 0.0, 45.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_leg",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.7071, 0.0, 0.0, Lin),
                    kf(0.625, 0.7071, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.1667, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 10.3453, 14.7669, 2.664, Lin),
                    kf(0.4583, 57.5, 0.0, 0.0, Lin),
                    kf(0.625, 0.0, 0.0, 0.0, Lin),
                    kf(0.7083, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.7083, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

pub(super) static CREAKING_INVULNERABLE: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 0.2917,
        looping: false,
        channels: &[
            KfChannel {
                part: "upper_body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, -5.0, 0.0, 0.0, Lin),
                    kf(0.1667, 5.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 17.5, 0.0, 0.0, Lin),
                    kf(0.1667, -15.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.25, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 20.0, 0.0, 0.0, Lin),
                    kf(0.1667, -15.0, 0.0, 0.0, Lin),
                    kf(0.25, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.25, 0.0, 0.0, 0.0, Lin)],
            },
        ],
    }
};

pub(super) static CREAKING_DEATH: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 2.25,
        looping: false,
        channels: &[
            KfChannel {
                part: "upper_body",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, -40.0, 0.0, 0.0, Lin),
                    kf(0.1667, -5.0, 0.0, 0.0, Lin),
                    kf(0.2917, 7.5, 0.0, 0.0, Lin),
                    kf(0.5833, 16.25, 0.0, 0.0, Lin),
                    kf(0.6667, 29.0814, 62.5516, 26.5771, Lin),
                    kf(0.75, 12.2115, 0.0, 0.0, Lin),
                    kf(1.0, 10.25, 0.0, 0.0, Lin),
                    kf(1.0417, -47.64, 0.0, 0.0, Lin),
                    kf(1.125, 21.96, 0.0, 0.0, Lin),
                    kf(1.25, 12.5, 0.0, 0.0, Lin),
                    kf(2.25, 17.3266, 7.9022, -0.1381, Lin),
                ],
            },
            KfChannel {
                part: "upper_body",
                target: KfTarget::Pos,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.557, 1.2659, Lin),
                    kf(0.1667, 0.0, -2.0889, -0.3493, Lin),
                    kf(0.2917, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_body",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, 0.0, 0.1, 0.0, Lin),
                    kf(0.1667, 0.0, -0.1, 0.0, Lin),
                    kf(0.2917, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.2917, -10.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(1.25, -10.0, 0.0, 0.0, Lin),
                    kf(1.5417, -10.0, 0.0, 0.0, Lin),
                    kf(1.5833, -12.1479, -34.3927, 6.9326, Lin),
                    kf(1.6667, -10.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "right_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2917, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.2917, -10.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.0, Lin),
                    kf(0.8333, -4.4444, 0.0, 0.0, Lin),
                    kf(0.875, -26.7402, -78.831, 26.3025, Lin),
                    kf(0.9583, -5.5556, 0.0, 0.0, Lin),
                    kf(1.25, -10.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "left_arm",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2917, 0.0, 0.0, 0.0, Lin)],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.0833, -5.0, 0.0, 0.0, Lin),
                    kf(0.2917, 10.0, 0.0, 0.0, Lin),
                    kf(0.5, 2.5, 0.0, 0.0, Lin),
                    kf(0.5417, 5.5, 0.0, 0.0, Lin),
                    kf(0.5833, -67.4168, -12.9552, -8.0231, Lin),
                    kf(0.6667, 8.5, 0.0, 0.0, Lin),
                    kf(1.0, 10.773, -29.5608, -5.3627, Lin),
                    kf(1.25, 10.0, 0.0, 0.0, Lin),
                    kf(1.7917, 10.0, 0.0, 0.0, Lin),
                    kf(1.8333, 12.9625, 39.2735, 8.2901, Lin),
                    kf(1.9167, 10.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "head",
                target: KfTarget::Pos,
                frames: &[kf(0.0, 0.0, 0.0, 0.0, Lin), kf(0.2917, 0.0, 0.0, 0.0, Lin)],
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
            (&CREAKING_WALK, 1.125, true, 8, 53),
            (&CREAKING_ATTACK, 0.7083, true, 14, 68),
            (&CREAKING_INVULNERABLE, 0.2917, false, 6, 19),
            (&CREAKING_DEATH, 2.25, false, 9, 52),
        ]);
    }
}
