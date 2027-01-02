use glam::Vec3;

use super::entity_model::{
    BakedEntityModel, EntityPart, FACE_ALL, FACE_NEG_X, FACE_POS_X, ModelConvention, ModelCube,
    PartAnim, bake_model, bake_model_y_up, generate_cube_vertices,
};
use crate::resources::{ResourceId, resource_id};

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

/// `BellModel.createBodyLayer`: the body and the lip that hangs with it.
pub fn bake_bell_model() -> BakedEntityModel {
    let part = |name: &str, offset, cube, parent| EntityPart {
        name: name.into(),
        offset,
        default_rotation: Vec3::ZERO,
        cubes: vec![cube],
        parent,
    };
    bake_model_y_up(
        vec![
            part(
                "bell_body",
                Vec3::new(8.0, 12.0, 8.0),
                cube([-3.0, -6.0, -3.0], [6.0, 7.0, 6.0], (0, 0)),
                None,
            ),
            part(
                "bell_base",
                Vec3::new(-8.0, -12.0, -8.0),
                cube([4.0, 4.0, 4.0], [8.0, 2.0, 8.0], (0, 13)),
                Some(0),
            ),
        ],
        32,
        32,
    )
}

/// `ConduitRenderer`'s shell, cage, wind and eye layers.
pub fn bake_conduit_models() -> [BakedEntityModel; 4] {
    let part = |name, origin, size, deformation, tex: (u32, u32)| {
        let mut cube = cube(origin, size, (0, 0));
        cube.deformation = deformation;
        let mut model = bake_literal(&[(name, Vec3::ZERO, 0.0, cube)], tex, FACE_ALL);
        model.parts[0].cubes = vec![cube];
        model
    };
    [
        part("shell", [-3.0; 3], [6.0; 3], 0.0, (32, 16)),
        part("shell", [-4.0; 3], [8.0; 3], 0.0, (32, 16)),
        part("wind", [-8.0; 3], [16.0; 3], 0.0, (64, 32)),
        part("eye", [-4.0, -4.0, 0.0], [8.0, 8.0, 0.0], 0.01, (16, 16)),
    ]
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

    /// The item, and the block's name: `<stem>_skull` or `<stem>_head`.
    pub fn item_name(self) -> &'static str {
        match self {
            Self::Skeleton => "skeleton_skull",
            Self::WitherSkeleton => "wither_skeleton_skull",
            Self::Player => "player_head",
            Self::Zombie => "zombie_head",
            Self::Creeper => "creeper_head",
            Self::Piglin => "piglin_head",
            Self::Dragon => "dragon_head",
        }
    }

    /// The kind of a skull block and whether it is the wall one
    /// (`<stem>_wall_skull`).
    pub fn from_block(name: &str) -> Option<(Self, bool)> {
        Self::ALL.into_iter().find_map(|kind| {
            let item = kind.item_name();
            let (stem, suffix) = item.split_at(item.rfind('_')?);
            if name == item {
                return Some((kind, false));
            }
            let wall = name.strip_prefix(stem)?.strip_suffix(suffix)?;
            (wall == "_wall").then_some((kind, true))
        })
    }

    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|&kind| kind == self).unwrap_or(0) as u32
    }

    /// The default texture (`SkullBlockRenderer.SKIN_BY_TYPE`; the player's
    /// is `DefaultPlayerSkin`'s wide Steve).
    pub const fn texture(self) -> ResourceId {
        match self {
            Self::Skeleton => resource_id!("minecraft:textures/entity/skeleton/skeleton.png"),
            Self::WitherSkeleton => {
                resource_id!("minecraft:textures/entity/skeleton/wither_skeleton.png")
            }
            Self::Player => resource_id!("minecraft:textures/entity/player/wide/steve.png"),
            Self::Zombie => resource_id!("minecraft:textures/entity/zombie/zombie.png"),
            Self::Creeper => resource_id!("minecraft:textures/entity/creeper/creeper.png"),
            Self::Piglin => resource_id!("minecraft:textures/entity/piglin/piglin.png"),
            Self::Dragon => resource_id!("minecraft:textures/entity/enderdragon/dragon.png"),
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

pub fn part_named(model: &BakedEntityModel, name: &str) -> Option<usize> {
    model.parts.iter().position(|part| part.name == name)
}

/// `DragonHeadModel.setupAnim`'s jaw and `PiglinHeadModel.setupAnim`'s
/// ears at `animation_pos`; the other skulls don't move.
pub fn skull_pose(model: &BakedEntityModel, animation_pos: f32) -> PartAnim {
    let wave = animation_pos * std::f32::consts::PI * 0.2;
    let mut rotation = Vec::new();
    if let Some(jaw) = part_named(model, "jaw") {
        rotation.push((
            jaw,
            Vec3::new(((f64::from(wave).sin() + 1.0) as f32) * 0.2, 0.0, 0.0),
        ));
    }
    if let Some(ear) = part_named(model, "left_ear") {
        let z = (-((f64::from(wave * 1.2).cos()) + 2.5)) as f32 * 0.2;
        rotation.push((ear, Vec3::new(0.0, 0.0, z)));
    }
    if let Some(ear) = part_named(model, "right_ear") {
        let z = ((f64::from(wave).cos() + 2.5) as f32) * 0.2;
        rotation.push((ear, Vec3::new(0.0, 0.0, z)));
    }
    PartAnim {
        rotation,
        ..Default::default()
    }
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
        assert_eq!(shell.parts[0].cubes.len(), 1);
        for model in [&shell, &cage, &wind, &eye] {
            assert_eq!(model.part_ranges.len(), 1);
            assert!(model.part_ranges[0].1 > 0);
        }
        assert_eq!(shell.part_ranges[0].1, wind.part_ranges[0].1);
    }

    #[test]
    fn the_bell_s_lip_swings_with_its_body() {
        let model = bake_bell_model();
        assert_eq!(model.parts[1].parent, Some(0));
        let still = model.compute_part_transforms(&PartAnim::default());
        assert_eq!(still[1], glam::Mat4::IDENTITY);
        let swung = model.compute_part_transforms(&PartAnim {
            rotation: vec![(0, Vec3::new(0.5, 0.0, 0.0))],
            ..Default::default()
        });
        assert_eq!(
            swung[1],
            swung[0] * glam::Mat4::from_translation(-model.parts[0].offset / 16.0)
        );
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
