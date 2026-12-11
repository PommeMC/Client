//! `NautilusAnimation` keyframe tables, converted mechanically from the
//! decompiled definitions (`scaleVec` values stored as `v - 1`).

use super::{KfAnim, KfChannel, KfTarget, Kfi, kf};

pub(super) static NAUTILUS_SWIMMING: KfAnim = {
    use Kfi::Lin;
    KfAnim {
        length: 1.0,
        looping: true,
        channels: &[
            KfChannel {
                part: "body",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.2, Lin),
                    kf(0.75, 0.0, 0.0, -0.1, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_mouth",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 30.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "upper_mouth",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.4, Lin),
                    kf(0.75, 0.0, 0.0, -0.1, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "inner_mouth",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, -0.2, -0.2, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, -0.1, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "lower_mouth",
                target: KfTarget::Rot,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, -30.0, 0.0, 0.0, Lin),
                    kf(0.75, 0.0, 0.0, 0.0, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
            KfChannel {
                part: "lower_mouth",
                target: KfTarget::Scale,
                frames: &[
                    kf(0.0, 0.0, 0.0, 0.0, Lin),
                    kf(0.5, 0.0, 0.0, 0.4, Lin),
                    kf(0.75, 0.0, 0.0, -0.1, Lin),
                    kf(0.875, 0.0, 0.0, 0.0, Lin),
                    kf(1.0, 0.0, 0.0, 0.0, Lin),
                ],
            },
        ],
    }
};
