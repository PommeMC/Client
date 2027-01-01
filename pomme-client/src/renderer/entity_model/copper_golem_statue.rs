//! Copper golem statue: the copper golem's pose layers
//! `CopperGolemStatueBlockRenderer` draws, one per
//! `CopperGolemStatueBlock.Pose`. `CopperGolemStatueModel.setupAnim` sets the
//! root to y 0, so the posed layers' top-level parts are moved 24 down here, as
//! the standing one is.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_3, FRAC_PI_4, PI};

use glam::Vec3;

use super::{
    BakedEntityModel, bake_copper_golem_model, bake_model, deformed, rotated, vbox, vpart,
};

/// `CopperGolemStatueBlock.Pose`, in its order.
pub const STATUE_POSES: [&str; 4] = ["standing", "sitting", "running", "star"];

pub fn bake_copper_golem_statue_model(pose: usize) -> BakedEntityModel {
    match STATUE_POSES[pose] {
        "sitting" => bake_sitting(),
        "running" => bake_running(),
        "star" => bake_star(),
        _ => bake_copper_golem_model(),
    }
}

/// Vanilla `CopperGolemModel.createSittingPoseBodyLayer`.
fn bake_sitting() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 21.0, 2.325),
            vec![
                vbox((3, 19), (-3.0, -4.0, -4.525), (6.0, 1.0, 6.0)),
                vbox((0, 15), (-4.0, -3.0, -3.525), (8.0, 6.0, 6.0)),
            ],
        ),
        rotated(
            vpart(
                "body_r1",
                Some(0),
                Vec3::new(0.0, -1.0, -4.325),
                vec![vbox((3, 18), (-4.0, -3.0, -2.2), (8.0, 6.0, 3.0))],
            ),
            Vec3::new(0.0, 0.0, -PI),
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -6.0, -0.2),
            vec![
                deformed(vbox((37, 8), (-1.0, -7.0, -3.3), (2.0, 4.0, 2.0)), -0.015),
                deformed(vbox((37, 0), (-2.0, -11.0, -4.3), (4.0, 4.0, 4.0)), -0.015),
                vbox((0, 0), (-4.0, -3.0, -7.325), (8.0, 5.0, 10.0)),
                vbox((56, 0), (-1.0, 0.0, -8.325), (2.0, 3.0, 2.0)),
            ],
        ),
        rotated(
            vpart("right_arm", Some(0), Vec3::new(-4.0, -5.6, -1.8), vec![]),
            Vec3::new(0.4363, 0.0, 0.0),
        ),
        rotated(
            vpart(
                "right_arm_r1",
                Some(3),
                Vec3::new(0.0, 0.0893, 0.1198),
                vec![vbox((36, 16), (-3.075, -0.9733, -1.9966), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(-FRAC_PI_3, 0.0, 0.0),
        ),
        rotated(
            vpart("left_arm", Some(0), Vec3::new(4.0, -5.6, -1.7), vec![]),
            Vec3::new(0.4363, 0.0, 0.0),
        ),
        rotated(
            vpart(
                "left_arm_r1",
                Some(5),
                Vec3::new(0.0, -0.0015, -0.0808),
                vec![vbox((50, 16), (0.075, -1.0443, -1.8997), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(-FRAC_PI_3, 0.0, 0.0),
        ),
        vpart("right_leg", None, Vec3::new(-2.1, 21.9, -2.075), vec![]),
        rotated(
            vpart(
                "right_leg_r1",
                Some(7),
                Vec3::new(0.05, -1.9, 1.075),
                vec![vbox((0, 27), (-2.0, 0.975, 0.0), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(-FRAC_PI_2, 0.0, 0.0),
        ),
        vpart("left_leg", None, Vec3::new(2.0, 22.0, -2.075), vec![]),
        rotated(
            vpart(
                "left_leg_r1",
                Some(9),
                Vec3::new(0.05, -2.0, 1.075),
                vec![vbox((16, 27), (-2.0, 0.975, 0.0), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(-FRAC_PI_2, 0.0, 0.0),
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `CopperGolemModel.createRunningPoseBodyLayer`.
fn bake_running() -> BakedEntityModel {
    let parts = vec![
        vpart("body", None, Vec3::new(-1.064, 19.0, 0.0), vec![]),
        rotated(
            vpart(
                "body_r1",
                Some(0),
                Vec3::new(1.1, 0.1, 0.7),
                vec![vbox((0, 15), (-4.02, -6.116, -3.5), (8.0, 6.0, 6.0))],
            ),
            Vec3::new(0.1204, -0.0064, -0.0779),
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.7, -5.6, -1.8),
            vec![
                vbox((0, 0), (-4.0, -5.1, -5.0), (8.0, 5.0, 10.0)),
                vbox((56, 0), (-1.02, -2.1, -6.0), (2.0, 3.0, 2.0)),
                deformed(vbox((37, 8), (-1.02, -9.1, -1.0), (2.0, 4.0, 2.0)), -0.015),
                deformed(vbox((37, 0), (-2.0, -13.1, -2.0), (4.0, 4.0, 4.0)), -0.015),
            ],
        ),
        vpart("right_arm", Some(0), Vec3::new(-4.0, -6.0, 0.0), vec![]),
        rotated(
            vpart(
                "right_arm_r1",
                Some(3),
                Vec3::new(0.7, -0.248, -1.62),
                vec![vbox((36, 16), (-3.052, -1.11, -2.036), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(1.0036, 0.0, 0.0),
        ),
        vpart("left_arm", Some(0), Vec3::new(4.0, -6.0, 0.0), vec![]),
        rotated(
            vpart(
                "left_arm_r1",
                Some(5),
                Vec3::new(0.732, 0.0, 0.0),
                vec![vbox((50, 16), (0.032, -1.1, -2.0), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(-0.8715, -0.0535, -0.0449),
        ),
        vpart("right_leg", None, Vec3::new(-3.064, 19.0, 0.0), vec![]),
        rotated(
            vpart(
                "right_leg_r1",
                Some(7),
                Vec3::new(1.048, 0.0, -0.9),
                vec![vbox((0, 27), (-1.856, -0.1, -1.09), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(-0.8727, 0.0, 0.0),
        ),
        vpart("left_leg", None, Vec3::new(0.936, 19.0, 0.0), vec![]),
        rotated(
            vpart(
                "left_leg_r1",
                Some(9),
                Vec3::new(1.0, 0.0, 0.0),
                vec![vbox((16, 27), (-2.088, -0.1, -2.0), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(FRAC_PI_4, 0.0, 0.0),
        ),
    ];
    bake_model(parts, 64, 64)
}

/// Vanilla `CopperGolemModel.createStarPoseBodyLayer`. Its empty
/// `rightItem` part is left out.
fn bake_star() -> BakedEntityModel {
    let parts = vec![
        vpart(
            "body",
            None,
            Vec3::new(0.0, 19.0, 0.0),
            vec![vbox((0, 15), (-4.0, -6.0, -3.0), (8.0, 6.0, 6.0))],
        ),
        vpart(
            "head",
            Some(0),
            Vec3::new(0.0, -6.0, 0.0),
            vec![
                vbox((0, 0), (-4.0, -5.0, -5.0), (8.0, 5.0, 10.0)),
                vbox((56, 0), (-1.0, -2.0, -6.0), (2.0, 3.0, 2.0)),
                deformed(vbox((37, 8), (-1.0, -9.0, -1.0), (2.0, 4.0, 2.0)), -0.015),
                deformed(vbox((37, 0), (-2.0, -13.0, -2.0), (4.0, 4.0, 4.0)), -0.015),
            ],
        ),
        vpart("right_arm", Some(0), Vec3::new(-4.0, -6.0, 0.0), vec![]),
        rotated(
            vpart(
                "right_arm_r1",
                Some(2),
                Vec3::new(1.0, 1.0, 0.0),
                vec![vbox((36, 16), (-1.5, -5.0, -2.0), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, 1.9199),
        ),
        vpart("left_arm", Some(0), Vec3::new(4.0, -6.0, 0.0), vec![]),
        rotated(
            vpart(
                "left_arm_r1",
                Some(4),
                Vec3::new(-1.0, 1.0, 0.0),
                vec![vbox((50, 16), (-1.5, -5.0, -2.0), (3.0, 10.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, -1.9199),
        ),
        vpart("right_leg", None, Vec3::new(-3.0, 19.0, 0.0), vec![]),
        rotated(
            vpart(
                "right_leg_r1",
                Some(6),
                Vec3::new(0.35, 2.0, 0.01),
                vec![vbox((0, 27), (-2.0, -2.5, -2.0), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, 0.2618),
        ),
        vpart("left_leg", None, Vec3::new(1.0, 19.0, 0.0), vec![]),
        rotated(
            vpart(
                "left_leg_r1",
                Some(8),
                Vec3::new(1.65, 2.0, 0.0),
                vec![vbox((16, 27), (-2.0, -2.5, -2.0), (4.0, 5.0, 4.0))],
            ),
            Vec3::new(0.0, 0.0, -0.2618),
        ),
    ];
    bake_model(parts, 64, 64)
}
