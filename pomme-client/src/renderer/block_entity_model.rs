use glam::Vec3;

use super::entity_model::{
    BakedEntityModel, EntityPart, FACE_ALL, FACE_NEG_X, FACE_POS_X, ModelConvention, ModelCube,
    bake_model, bake_model_y_up, generate_cube_vertices,
};

/// Shulker box, closed state. Matches vanilla `ShulkerModel`: a 16x12x16 lid
/// stacked on a 16x8x16 base, with the lid's bottom flush against the base's
/// top. Texture is 64x64 `entity/shulker/shulker_<color>.png`.
pub fn bake_shulker_box_model() -> BakedEntityModel {
    let base = EntityPart {
        name: "base".into(),
        offset: Vec3::new(0.0, 8.0, 0.0),
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::new(-8.0, 8.0, -8.0),
            size: Vec3::new(16.0, 8.0, 16.0),
            tex_offset: (0, 28),
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    let lid = EntityPart {
        name: "lid".into(),
        offset: Vec3::new(0.0, 24.0, 0.0),
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::new(-8.0, -16.0, -8.0),
            size: Vec3::new(16.0, 12.0, 16.0),
            tex_offset: (0, 0),
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    bake_model(vec![lid, base], 64, 64)
}

/// A model in the literal space vanilla's `ModelPart`s are written in: one
/// part per cube, at its `PartPose` offset and Y rotation. The caller's
/// matrix is the renderer's own, flips included.
fn bake_literal(
    parts: &[(&str, Vec3, f32, ModelCube)],
    tex: (u32, u32),
    faces: u8,
) -> BakedEntityModel {
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();
    let mut baked = Vec::new();
    for (name, offset, y_rot, cube) in parts {
        let start = vertices.len() as u32;
        generate_cube_vertices(cube, tex.0, tex.1, faces, false, &mut vertices);
        part_ranges.push((start, vertices.len() as u32 - start));
        baked.push(EntityPart {
            name: (*name).into(),
            offset: *offset,
            default_rotation: Vec3::new(0.0, *y_rot, 0.0),
            cubes: Vec::new(),
            parent: None,
        });
    }
    BakedEntityModel::new(baked, vertices, part_ranges).with_convention(ModelConvention::BlockYUp)
}

fn cube(origin: [f32; 3], size: [f32; 3], tex_offset: (i32, i32)) -> ModelCube {
    ModelCube {
        origin: origin.into(),
        size: size.into(),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    }
}

/// The 64x32 `entity/signs` textures.
const SIGN_TEXTURE: (u32, u32) = (64, 32);

/// `StandingSignRenderer.createSignLayer` as it was before 26.2, standing
/// then wall: the board, and a standing sign's stick.
pub fn bake_sign_models() -> Vec<BakedEntityModel> {
    let board = (
        "sign",
        Vec3::ZERO,
        0.0,
        cube([-12.0, -14.0, -1.0], [24.0, 12.0, 2.0], (0, 0)),
    );
    let stick = (
        "stick",
        Vec3::ZERO,
        0.0,
        cube([-1.0, -2.0, -1.0], [2.0, 14.0, 2.0], (0, 14)),
    );
    vec![
        bake_literal(&[board, stick], SIGN_TEXTURE, FACE_ALL),
        bake_literal(&[board], SIGN_TEXTURE, FACE_ALL),
    ]
}

/// `BannerModel.createBodyLayer` with `BannerFlagModel.createFlagLayer`,
/// standing then wall: the pole (standing only), the bar and the flag, on
/// the 64x64 `entity/banner/banner_base` texture.
pub fn bake_banner_models() -> [BakedEntityModel; 2] {
    let model = |standing: bool| {
        let (top, z) = if standing {
            (-44.0, -1.0)
        } else {
            (-20.5, 9.5)
        };
        let bar = (
            "bar",
            Vec3::ZERO,
            0.0,
            cube([-10.0, top, z], [20.0, 2.0, 2.0], (0, 42)),
        );
        let flag = (
            BANNER_FLAG,
            Vec3::new(0.0, top, if standing { 0.0 } else { 10.5 }),
            0.0,
            cube([-10.0, 0.0, -2.0], [20.0, 40.0, 1.0], (0, 0)),
        );
        let pole = (
            "pole",
            Vec3::ZERO,
            0.0,
            cube([-1.0, -42.0, -1.0], [2.0, 42.0, 2.0], (44, 0)),
        );
        let parts: &[_] = if standing {
            &[pole, bar, flag]
        } else {
            &[bar, flag]
        };
        bake_literal(parts, (64, 64), FACE_ALL)
    };
    [model(true), model(false)]
}

/// The conduit's models and their texture sizes, in [`ConduitPart`] order:
/// the shell, the cage, the wind (the whole 22-frame strip) and the eye.
pub fn bake_conduit_models() -> [BakedEntityModel; 4] {
    let part = |name, origin, size, deformation, tex: (u32, u32)| {
        let mut cube = cube(origin, size, (0, 0));
        cube.deformation = deformation;
        let mut model = bake_literal(&[(name, Vec3::ZERO, 0.0, cube.clone())], tex, FACE_ALL);
        model.parts[0].cubes = vec![cube];
        model
    };
    [
        part("shell", [-3.0; 3], [6.0; 3], 0.0, (32, 16)),
        part("shell", [-4.0; 3], [8.0; 3], 0.0, (32, 16)),
        part("wind", [-8.0; 3], [16.0; 3], 0.0, CONDUIT_WIND_TEXTURE),
        part("eye", [-4.0, -4.0, 0.0], [8.0, 8.0, 0.0], 0.01, (16, 16)),
    ]
}

/// `entity/conduit/wind`: `frametime` ticks a 64x32 frame down its strip.
pub const CONDUIT_WIND_TEXTURE: (u32, u32) = (64, 704);
pub const CONDUIT_WIND_FRAMES: u32 = 22;
pub const CONDUIT_WIND_FRAME_HEIGHT: u32 = 32;
pub const CONDUIT_WIND_FRAME_TICKS: i64 = 3;

/// `BannerFlagModel`'s waving part, the one the pattern layers draw over.
pub const BANNER_FLAG: &str = "flag";

/// `HangingSignRenderer.createHangingSignLayer` as it was before 26.2:
/// ceiling, ceiling middle, then wall.
pub fn bake_hanging_sign_models() -> Vec<BakedEntityModel> {
    use std::f32::consts::FRAC_PI_4;

    let board = (
        "board",
        Vec3::ZERO,
        0.0,
        cube([-7.0, 0.0, -1.0], [14.0, 10.0, 2.0], (0, 12)),
    );
    let plank = (
        "plank",
        Vec3::ZERO,
        0.0,
        cube([-8.0, -6.0, -2.0], [16.0, 2.0, 4.0], (0, 0)),
    );
    let chain = |name, x: f32, y_rot: f32, u| {
        (
            name,
            Vec3::new(x, -6.0, 0.0),
            y_rot,
            cube([-1.5, 0.0, 0.0], [3.0, 6.0, 0.0], (u, 6)),
        )
    };
    let chains = [
        chain("chainL1", -5.0, -FRAC_PI_4, 0),
        chain("chainL2", -5.0, FRAC_PI_4, 6),
        chain("chainR1", 5.0, -FRAC_PI_4, 0),
        chain("chainR2", 5.0, FRAC_PI_4, 6),
    ];
    let v_chains = (
        "vChains",
        Vec3::ZERO,
        0.0,
        cube([-6.0, -6.0, 0.0], [12.0, 6.0, 0.0], (14, 6)),
    );
    let with_chains = |first: &[_]| [first, &chains[..]].concat();
    vec![
        bake_literal(&with_chains(&[board]), SIGN_TEXTURE, FACE_ALL),
        bake_literal(&[board, v_chains], SIGN_TEXTURE, FACE_ALL),
        bake_literal(&with_chains(&[board, plank]), SIGN_TEXTURE, FACE_ALL),
    ]
}

/// One chest layer as parts [bottom, lid, lock], matching vanilla `ChestModel`
/// (single/double-left/double-right differ only in body/lock x extents and the
/// culled seam face). Texture 64x64; lid and lock pivot at offset (0, 9, 1).
/// Baked in literal y-up block space (`y_down: false`).
// TODO: full-bright; vanilla samples the lightmap at the block (pending
// lighting support in the entity pipeline).
fn bake_chest_layer(
    body_x0: f32,
    body_w: f32,
    lock_x0: f32,
    lock_w: f32,
    faces: u8,
) -> BakedEntityModel {
    let pivot = Vec3::new(0.0, 9.0, 1.0);
    bake_literal(
        &[
            (
                "bottom",
                Vec3::ZERO,
                0.0,
                cube([body_x0, 0.0, 1.0], [body_w, 10.0, 14.0], (0, 19)),
            ),
            (
                "lid",
                pivot,
                0.0,
                cube([body_x0, 0.0, 0.0], [body_w, 5.0, 14.0], (0, 0)),
            ),
            (
                "lock",
                pivot,
                0.0,
                cube([lock_x0, -2.0, 14.0], [lock_w, 4.0, 1.0], (0, 0)),
            ),
        ],
        (64, 64),
        faces,
    )
}

/// Chest models in variant order [single, double-left, double-right], from
/// vanilla `ChestModel::createSingleBodyLayer` / `createDoubleBodyLeftLayer` /
/// `createDoubleBodyRightLayer`.
// TODO: copper chest variants (26.2) are not rendered yet.
pub fn bake_chest_models() -> Vec<BakedEntityModel> {
    vec![
        bake_chest_layer(1.0, 14.0, 7.0, 2.0, FACE_ALL),
        bake_chest_layer(0.0, 15.0, 0.0, 1.0, FACE_ALL & !FACE_NEG_X),
        bake_chest_layer(1.0, 15.0, 15.0, 1.0, FACE_ALL & !FACE_POS_X),
    ]
}

/// The skull and head kinds, vanilla `SkullBlock.Types`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkullKind {
    Skeleton,
    WitherSkeleton,
    Player,
    Zombie,
    Creeper,
    Piglin,
    Dragon,
}

impl SkullKind {
    pub const ALL: [Self; 7] = [
        Self::Skeleton,
        Self::WitherSkeleton,
        Self::Player,
        Self::Zombie,
        Self::Creeper,
        Self::Piglin,
        Self::Dragon,
    ];

    /// The item and its default texture (`SkullBlockRenderer.SKIN_BY_TYPE`;
    /// the player's is `DefaultPlayerSkin`'s wide Steve).
    pub fn item_and_texture(self) -> (&'static str, &'static str) {
        match self {
            Self::Skeleton => ("skeleton_skull", "entity/skeleton/skeleton"),
            Self::WitherSkeleton => ("wither_skeleton_skull", "entity/skeleton/wither_skeleton"),
            Self::Player => ("player_head", "entity/player/wide/steve"),
            Self::Zombie => ("zombie_head", "entity/zombie/zombie"),
            Self::Creeper => ("creeper_head", "entity/creeper/creeper"),
            Self::Piglin => ("piglin_head", "entity/piglin/piglin"),
            Self::Dragon => ("dragon_head", "entity/enderdragon/dragon"),
        }
    }

    /// The model layer's texture size.
    pub fn texture_size(self) -> (u32, u32) {
        match self {
            // `createMobHeadLayer`.
            Self::Skeleton | Self::WitherSkeleton | Self::Creeper => (64, 32),
            Self::Player | Self::Zombie | Self::Piglin => (64, 64),
            Self::Dragon => (256, 256),
        }
    }
}

/// Vanilla `ShieldModel.createLayer`: the plate and its handle, on a 64x64
/// texture, in the skull's literal y-up model space.
pub fn bake_shield_model() -> BakedEntityModel {
    let part = |name: &str, origin: [f32; 3], size: [f32; 3], tex_offset| EntityPart {
        name: name.into(),
        offset: Vec3::ZERO,
        default_rotation: Vec3::ZERO,
        cubes: vec![ModelCube {
            origin: Vec3::from(origin),
            size: Vec3::from(size),
            tex_offset,
            deformation: 0.0,
            mirror: false,
        }],
        parent: None,
    };
    bake_model(
        vec![
            part("plate", [-6.0, -11.0, -2.0], [12.0, 22.0, 1.0], (0, 0)),
            part("handle", [-1.0, -3.0, -1.0], [2.0, 6.0, 6.0], (26, 0)),
        ],
        64,
        64,
    )
    .with_convention(ModelConvention::BlockYUp)
}

/// Vanilla `SkullBlockRenderer.createModel`'s model for `kind`, posed as
/// `setupAnim` leaves it at `animationPos` 0 (the item's), in literal y-up
/// model space.
pub fn bake_skull_model(kind: SkullKind) -> BakedEntityModel {
    let cube = |origin: [f32; 3], size: [f32; 3], tex_offset: (i32, i32)| ModelCube {
        origin: Vec3::from(origin),
        size: Vec3::from(size),
        tex_offset,
        deformation: 0.0,
        mirror: false,
    };
    let part = |name: &str, offset: [f32; 3], rotation: [f32; 3], cubes, parent| EntityPart {
        name: name.into(),
        offset: Vec3::from(offset),
        default_rotation: Vec3::from(rotation),
        cubes,
        parent,
    };
    // `SkullModel.createHeadModel`.
    let skull_head = || cube([-4.0, -8.0, -4.0], [8.0; 3], (0, 0));
    let (parts, head_scale) = match kind {
        SkullKind::Skeleton | SkullKind::WitherSkeleton | SkullKind::Creeper => (
            vec![part("head", [0.0; 3], [0.0; 3], vec![skull_head()], None)],
            1.0,
        ),
        // `createHumanoidHeadLayer`: the head and its 0.25-inflated hat.
        SkullKind::Player | SkullKind::Zombie => {
            let hat = ModelCube {
                tex_offset: (32, 0),
                deformation: 0.25,
                ..skull_head()
            };
            (
                vec![part(
                    "head",
                    [0.0; 3],
                    [0.0; 3],
                    vec![skull_head(), hat],
                    None,
                )],
                1.0,
            )
        }
        // `PiglinHeadModel.createHeadModel` (`AbstractPiglinModel.addHead`);
        // `setupAnim` sets the ears' z rotation to ∓(cos 0 + 2.5) * 0.2.
        SkullKind::Piglin => (
            vec![
                part(
                    "head",
                    [0.0; 3],
                    [0.0; 3],
                    vec![
                        cube([-5.0, -8.0, -4.0], [10.0, 8.0, 8.0], (0, 0)),
                        cube([-2.0, -4.0, -5.0], [4.0, 4.0, 1.0], (31, 1)),
                        cube([2.0, -2.0, -5.0], [1.0, 2.0, 1.0], (2, 4)),
                        cube([-3.0, -2.0, -5.0], [1.0, 2.0, 1.0], (2, 0)),
                    ],
                    None,
                ),
                part(
                    "left_ear",
                    [4.5, -6.0, 0.0],
                    [0.0, 0.0, -0.7],
                    vec![cube([0.0, 0.0, -2.0], [1.0, 5.0, 4.0], (51, 6))],
                    Some(0),
                ),
                part(
                    "right_ear",
                    [-4.5, -6.0, 0.0],
                    [0.0, 0.0, 0.7],
                    vec![cube([-1.0, 0.0, -2.0], [1.0, 5.0, 4.0], (39, 6))],
                    Some(0),
                ),
            ],
            1.0,
        ),
        // `DragonHeadModel.createHeadLayer`; `setupAnim` opens the jaw to
        // (sin 0 + 1) * 0.2.
        SkullKind::Dragon => {
            let mirrored = |c: ModelCube| ModelCube { mirror: true, ..c };
            (
                vec![
                    part(
                        "head",
                        [0.0, -7.986666, 0.0],
                        [0.0; 3],
                        vec![
                            cube([-6.0, -1.0, -24.0], [12.0, 5.0, 16.0], (176, 44)),
                            cube([-8.0, -8.0, -10.0], [16.0; 3], (112, 30)),
                            mirrored(cube([-5.0, -12.0, -4.0], [2.0, 4.0, 6.0], (0, 0))),
                            mirrored(cube([-5.0, -3.0, -22.0], [2.0, 2.0, 4.0], (112, 0))),
                            cube([3.0, -12.0, -4.0], [2.0, 4.0, 6.0], (0, 0)),
                            cube([3.0, -3.0, -22.0], [2.0, 2.0, 4.0], (112, 0)),
                        ],
                        None,
                    ),
                    part(
                        "jaw",
                        [0.0, 4.0, -8.0],
                        [0.2, 0.0, 0.0],
                        vec![cube([-6.0, 0.0, -16.0], [12.0, 4.0, 16.0], (176, 65))],
                        Some(0),
                    ),
                ],
                0.75,
            )
        }
    };

    let (tex_w, tex_h) = kind.texture_size();
    let mut model = bake_model_y_up(parts, tex_w, tex_h);
    // `PartPose.scaled(0.75)` on the dragon's head.
    model.part_scales[0] = head_scale;
    model
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_conduit_has_a_part_for_each_of_its_models() {
        let [shell, cage, wind, eye] = bake_conduit_models();
        assert!(shell.parts[0].cubes.len() == 1);
        for model in [&shell, &cage, &wind, &eye] {
            assert_eq!(model.part_ranges.len(), 1);
            assert!(model.part_ranges[0].1 > 0);
        }
        assert_eq!(shell.part_ranges[0].1, wind.part_ranges[0].1);
    }
}
