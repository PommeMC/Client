use glam::Vec3;

use super::entity_model::{
    BakedEntityModel, EntityPart, FACE_ALL, FACE_NEG_X, FACE_POS_X, ModelConvention, ModelCube,
    PartAnim, bake_model, bake_model_y_up, generate_cube_vertices,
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

/// `BookModel.createBodyLayer` on the 64x32 `enchanting_table_book` texture:
/// the lids, seam, two page stacks and two flipping pages, in [`book_y_rots`]'s
/// order.
pub fn bake_book_model() -> BakedEntityModel {
    use std::f32::consts::FRAC_PI_2;

    let page = cube([0.0, -4.0, 0.0], [5.0, 8.0, 0.005], (24, 10));
    let parts = [
        (
            "left_lid",
            Vec3::new(0.0, 0.0, -1.0),
            0.0,
            cube([-6.0, -5.0, -0.005], [6.0, 10.0, 0.005], (0, 0)),
        ),
        (
            "right_lid",
            Vec3::new(0.0, 0.0, 1.0),
            0.0,
            cube([0.0, -5.0, -0.005], [6.0, 10.0, 0.005], (16, 0)),
        ),
        (
            "seam",
            Vec3::ZERO,
            FRAC_PI_2,
            cube([-1.0, -5.0, 0.0], [2.0, 10.0, 0.005], (12, 0)),
        ),
        (
            "left_pages",
            Vec3::ZERO,
            0.0,
            cube([0.0, -4.0, -0.99], [5.0, 8.0, 1.0], (0, 10)),
        ),
        (
            "right_pages",
            Vec3::ZERO,
            0.0,
            cube([0.0, -4.0, -0.01], [5.0, 8.0, 1.0], (12, 10)),
        ),
        ("flip_page1", Vec3::ZERO, 0.0, page.clone()),
        ("flip_page2", Vec3::ZERO, 0.0, page),
    ];
    bake_literal(&parts, (64, 32), FACE_ALL)
}

/// `BookModel.setupAnim`'s Y rotation of each part of [`bake_book_model`].
pub fn book_y_rots(openness: f32, page_flip1: f32, page_flip2: f32) -> [f32; 7] {
    use std::f32::consts::{FRAC_PI_2, PI};

    [
        PI + openness,
        -openness,
        FRAC_PI_2,
        openness,
        -openness,
        openness - openness * 2.0 * page_flip1,
        openness - openness * 2.0 * page_flip2,
    ]
}

/// `BookModel.State.forAnimation(0, 0.1, 0.9, 1.2)`, the book a lectern
/// holds, as `BookModel.setupAnim` poses it.
pub fn lectern_book_pose() -> PartAnim {
    const OPENNESS: f32 = 1.25 * 1.2;
    let y_rots = book_y_rots(OPENNESS, 0.1, 0.9);
    let page_x = Vec3::new(OPENNESS.sin(), 0.0, 0.0);
    PartAnim {
        rotation: y_rots
            .iter()
            .enumerate()
            .map(|(part, &y)| (part, Vec3::new(0.0, y, 0.0)))
            .collect(),
        translation: (3..7).map(|part| (part, page_x)).collect(),
        ..Default::default()
    }
}

/// `BannerFlagModel`'s waving part, the one the pattern layers draw over.
pub const BANNER_FLAG: &str = "flag";

/// `DecoratedPotRenderer`'s parts drawn in the base texture: the neck, then
/// the top and bottom planes.
pub const POT_BASE_PARTS: usize = 3;

/// A pot part's name, pivot, rotation, cubes, drawn faces and texture size.
type PotPart<'a> = (&'a str, [f32; 3], [f32; 3], &'a [ModelCube], u8, (u32, u32));

/// `DecoratedPotRenderer.createBaseLayer` (32x32) and `createSidesLayer`
/// (16x16) as one model: [`POT_BASE_PARTS`] parts, then the front, back, left
/// and right sides.
pub fn bake_decorated_pot_model() -> BakedEntityModel {
    use std::f32::consts::{FRAC_PI_2, PI};

    const NORTH: u8 = 1;
    let plane = |size: [f32; 3], tex_offset| cube([0.0; 3], size, tex_offset);
    let neck = [
        ModelCube {
            deformation: -0.1,
            ..cube([4.0, 17.0, 4.0], [8.0, 3.0, 8.0], (0, 0))
        },
        ModelCube {
            deformation: 0.2,
            ..cube([5.0, 20.0, 5.0], [6.0, 1.0, 6.0], (0, 5))
        },
    ];
    let top_bottom = plane([14.0, 0.0, 14.0], (-14, 13));
    let side = plane([14.0, 16.0, 0.0], (1, 0));
    let base = (32, 32);
    let sides = (16, 16);
    let layout: [PotPart; 7] = [
        (
            "neck",
            [0.0, 37.0, 16.0],
            [PI, 0.0, 0.0],
            &neck,
            FACE_ALL,
            base,
        ),
        (
            "top",
            [1.0, 16.0, 1.0],
            [0.0; 3],
            &[top_bottom],
            FACE_ALL,
            base,
        ),
        (
            "bottom",
            [1.0, 0.0, 1.0],
            [0.0; 3],
            &[top_bottom],
            FACE_ALL,
            base,
        ),
        (
            "front",
            [1.0, 16.0, 15.0],
            [PI, 0.0, 0.0],
            &[side],
            NORTH,
            sides,
        ),
        (
            "back",
            [15.0, 16.0, 1.0],
            [0.0, 0.0, PI],
            &[side],
            NORTH,
            sides,
        ),
        (
            "left",
            [1.0, 16.0, 1.0],
            [0.0, -FRAC_PI_2, PI],
            &[side],
            NORTH,
            sides,
        ),
        (
            "right",
            [15.0, 16.0, 15.0],
            [0.0, FRAC_PI_2, PI],
            &[side],
            NORTH,
            sides,
        ),
    ];
    let mut vertices = Vec::new();
    let mut part_ranges = Vec::new();
    let mut parts = Vec::new();
    for (name, offset, rotation, cubes, faces, tex) in layout {
        let start = vertices.len() as u32;
        for cube in cubes {
            generate_cube_vertices(cube, tex.0, tex.1, faces, false, &mut vertices);
        }
        part_ranges.push((start, vertices.len() as u32 - start));
        parts.push(EntityPart {
            name: name.into(),
            offset: Vec3::from(offset),
            default_rotation: Vec3::from(rotation),
            cubes: Vec::new(),
            parent: None,
        });
    }
    BakedEntityModel::new(parts, vertices, part_ranges).with_convention(ModelConvention::BlockYUp)
}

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
    fn a_book_is_seven_parts_posed_by_its_y_rotations() {
        let model = bake_book_model();
        assert_eq!(model.parts.len(), 7);
        let pose = lectern_book_pose();
        assert_eq!(pose.rotation.len(), 7);
        assert_eq!(pose.translation.len(), 4);
        let left_pages = pose.rotation[3].1.y;
        assert!((left_pages - 1.5).abs() < 1e-6);
        assert!((pose.translation[0].1.x - 1.5f32.sin()).abs() < 1e-6);
    }

    #[test]
    fn a_decorated_pot_is_its_base_then_four_one_face_sides() {
        let model = bake_decorated_pot_model();
        let names: Vec<_> = model.parts.iter().map(|part| part.name.as_str()).collect();
        assert_eq!(
            names,
            ["neck", "top", "bottom", "front", "back", "left", "right"]
        );
        let counts: Vec<_> = model.part_ranges.iter().map(|&(_, count)| count).collect();
        // Two boxes of six faces; each plane's six faces, one split where the
        // texture wraps; one face for each side.
        assert_eq!(counts, [72, 42, 42, 6, 6, 6, 6]);
    }
}
