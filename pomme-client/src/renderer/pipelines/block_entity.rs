use std::collections::HashMap;

use pomme_registry::builtin::BlockEntityKind;

use crate::position::BlockPos;
use crate::renderer::block_entity_model::SkullKind;
use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::atlas::{MAX_MIP_LEVEL, MippedSprite, SpritePlayback};
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::{
    BakedEntityModel, EntityVertex, ModelConvention, PartAnim, STATUE_POSES,
    bake_copper_golem_statue_model,
};
use crate::renderer::pipelines::block_overlay;
use crate::renderer::pipelines::entity_renderer::{
    BlendMode, ENTITY_ALPHA_CUTOFF, ModelInput, WHITE_TINT, create_pipeline, fallback_texture,
};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::{block_entity_model, rhi, util};
use crate::resources::{ResourceId, ResourceManager, resource_id};
use crate::world::block_entity::DYE_COLOR_NAMES;

pub struct BlockEntityRenderInfo {
    pub pos: BlockPos,
    pub kind: BlockEntityKind,
    pub yaw: f32,
    /// Texture-variant index; the model index is `variant % models.len()`, so
    /// chest variants (material-major, [single, left, right] per material)
    /// fold to their type's model and single-model kinds always use model 0.
    pub variant: u32,
    /// Lid openness for chest/shulker, 0.0=closed to 1.0=open. Raw (un-eased);
    /// the pipeline applies a cubic ease at draw time.
    pub lid_open: f32,
    /// Vanilla `BlockEntityRenderState.lightCoords`.
    pub light: LightLevels,
    /// A sign's model and block-local matrix (`SignBlock::model_index`,
    /// `body_transformation`), in place of the variant's model turned by
    /// `yaw`.
    pub placement: Option<(u32, glam::Mat4)>,
    pub banner: Option<BannerRender>,
    /// A skull's `SkullBlockRenderState.animationProgress`.
    pub skull_animation: Option<f32>,
    /// The key of the owner's skin a player head draws with.
    pub head_skin: Option<String>,
    pub conduit: Option<ConduitRender>,
    pub pot: Option<PotRender>,
    pub bell_rotation: Option<glam::Vec3>,
}

/// `ConduitRenderState`, with the camera the eye faces.
pub struct ConduitRender {
    pub is_active: bool,
    /// `activeRotation`, in radians.
    pub active_rotation: f32,
    pub anim_time: f32,
    pub tick_count: i32,
    pub is_hunting: bool,
    pub camera_orientation: glam::Mat3,
}

/// One draw of the conduit, its matrix block-local.
struct ConduitPart {
    model: ConduitModel,
    texture: AtlasSprite,
    matrix: glam::Mat4,
}

/// `ConduitRenderer.submit`'s draws, in order.
fn conduit_parts(conduit: &ConduitRender) -> Vec<ConduitPart> {
    use std::f32::consts::{FRAC_PI_2, PI};

    use crate::physics::movement::mth_sin;

    let part = |model, texture, matrix| ConduitPart {
        model,
        texture,
        matrix,
    };
    let center = glam::Vec3::splat(0.5);
    if !conduit.is_active {
        let turn = glam::Mat4::from_rotation_y(conduit.active_rotation.to_radians());
        return vec![part(
            ConduitModel::Shell,
            AtlasSprite::Shell,
            glam::Mat4::from_translation(center) * turn,
        )];
    }
    let mut bob = mth_sin(conduit.anim_time * 0.1) / 2.0 + 0.5;
    bob = bob * bob + bob;
    let float_center = glam::Vec3::new(0.5, 0.3 + bob * 0.2, 0.5);
    let axis = glam::Vec3::new(0.5, 1.0, 0.5).normalize();
    let (wind_texture, wind_turn) = match conduit.tick_count / 66 % 3 {
        1 => (
            AtlasSprite::VerticalWind,
            glam::Mat4::from_rotation_x(FRAC_PI_2),
        ),
        2 => (AtlasSprite::Wind, glam::Mat4::from_rotation_z(FRAC_PI_2)),
        _ => (AtlasSprite::Wind, glam::Mat4::IDENTITY),
    };
    let wind = |matrix| part(ConduitModel::Wind, wind_texture, matrix);
    let eye_texture = if conduit.is_hunting {
        AtlasSprite::OpenEye
    } else {
        AtlasSprite::ClosedEye
    };
    vec![
        part(
            ConduitModel::Cage,
            AtlasSprite::Cage,
            glam::Mat4::from_translation(float_center)
                * glam::Mat4::from_axis_angle(axis, conduit.active_rotation),
        ),
        wind(glam::Mat4::from_translation(center) * wind_turn),
        wind(
            glam::Mat4::from_translation(center)
                * glam::Mat4::from_scale(glam::Vec3::splat(0.875))
                * glam::Mat4::from_quat(glam::Quat::from_euler(glam::EulerRot::XYZ, PI, 0.0, PI)),
        ),
        part(
            ConduitModel::Eye,
            eye_texture,
            glam::Mat4::from_translation(float_center)
                * glam::Mat4::from_scale(glam::Vec3::splat(0.5))
                * glam::Mat4::from_quat(glam::Quat::from_mat3(&conduit.camera_orientation))
                * glam::Mat4::from_rotation_z(PI)
                * glam::Mat4::from_rotation_y(PI)
                * glam::Mat4::from_scale(glam::Vec3::splat(4.0 / 3.0)),
        ),
    ]
}

/// `info`'s block corner, relative to `anchor`.
fn block_matrix(info: &BlockEntityRenderInfo, anchor: glam::DVec3) -> glam::Mat4 {
    glam::Mat4::from_translation((info.pos.corner() - anchor).as_vec3())
}

/// The crumbling overlay of the block entities that submit their own.
// TODO: the other kinds.
pub fn crumbling(
    info: &BlockEntityRenderInfo,
    anchor: glam::DVec3,
) -> Vec<block_overlay::OverlayVertex> {
    let origin = (info.pos.corner() - anchor).as_vec3().to_array();
    let mut vertices = Vec::new();
    if let Some(conduit) = &info.conduit {
        // Only the shell and the cage are passed `breakProgress`.
        let models = block_entity_model::bake_conduit_models();
        for part in conduit_parts(conduit) {
            if matches!(part.model, ConduitModel::Shell | ConduitModel::Cage) {
                let model = &models[part.model as usize].vertices;
                block_overlay::push_model_triangles(&mut vertices, model, part.matrix, origin);
            }
        }
    } else if info.bell_rotation.is_some() {
        let model = block_entity_model::bake_bell_model();
        push_posed_model(&mut vertices, info, &model, glam::Mat4::IDENTITY, origin);
    } else if let (Some(_), Some((kind, placement))) = (info.skull_animation, info.placement) {
        let model = block_entity_model::bake_skull_model(SkullKind::ALL[kind as usize]);
        push_posed_model(&mut vertices, info, &model, placement, origin);
    } else if info.kind == BlockEntityKind::CopperGolemStatue {
        let model = bake_copper_golem_statue_model(info.variant as usize % STATUE_POSES.len());
        let matrix = model_matrix(info, &model, info.pos.corner());
        push_posed_model(&mut vertices, info, &model, matrix, origin);
    }
    vertices
}

pub fn cracks_block_model(info: &BlockEntityRenderInfo) -> bool {
    info.bell_rotation.is_some()
}

fn push_posed_model(
    vertices: &mut Vec<block_overlay::OverlayVertex>,
    info: &BlockEntityRenderInfo,
    model: &BakedEntityModel,
    matrix: glam::Mat4,
    origin: [f32; 3],
) {
    let transforms = model.compute_part_transforms(&part_anim(info, model));
    for (&(start, count), transform) in model.part_ranges.iter().zip(transforms) {
        let part = &model.vertices[start as usize..(start + count) as usize];
        block_overlay::push_model_triangles(vertices, part, matrix * transform, origin);
    }
}

/// Indexes [`ATLAS_SPRITES`].
#[derive(Clone, Copy)]
enum AtlasSprite {
    Shell,
    Cage,
    Wind,
    VerticalWind,
    ClosedEye,
    OpenEye,
    BellBody,
}

/// Indexes `bake_conduit_models`.
#[derive(Clone, Copy)]
enum ConduitModel {
    Shell,
    Cage,
    Wind,
    Eye,
}

/// A decorated pot's four sides.
pub struct PotRender {
    /// `DecoratedPotRenderer.getSideSprite`'s pattern `asset_id` per side, in
    /// front, back, left, right; `None` is the blank side.
    pub sides: [Option<String>; 4],
}

/// A banner's sway and the layers drawn over its flag.
pub struct BannerRender {
    /// `BannerRenderState.phase`.
    pub phase: f32,
    /// Each layer's pattern `asset_id` and dye tint, [`BANNER_PATTERN_BASE`]
    /// first.
    pub layers: Vec<(String, [f32; 4])>,
}

/// The block entities to draw, the first `camera_len` of them the ones the
/// camera sees. The shadow pass draws them all, as the camera's occlusion
/// doesn't hide a shadow.
#[derive(Clone, Copy)]
pub struct BlockEntityList<'a> {
    pub items: &'a [BlockEntityRenderInfo],
    pub camera_len: usize,
}

impl<'a> BlockEntityList<'a> {
    pub fn camera(self) -> &'a [BlockEntityRenderInfo] {
        &self.items[..self.camera_len]
    }
}

struct TextureSlot {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
}

impl TextureSlot {
    fn destroy(&mut self, device: &rhi::backend::Device) {
        std::mem::take(&mut self.texture).destroy(device);
        self.set.destroy(device);
    }
}

/// A sprite of the block atlas, each of its frames in a texture of its own.
struct SpriteSlots {
    frames: Vec<TextureSlot>,
    playback: SpritePlayback,
}

impl SpriteSlots {
    fn shown(&self) -> &TextureSlot {
        &self.frames[self.playback.slot()]
    }
}

struct KindEntry {
    /// Model variants sharing one vertex buffer; their `part_ranges` are
    /// rebased to be buffer-absolute at build time.
    models: Vec<BakedEntityModel>,
    vertex_buffer: rhi::backend::Buffer,
    textures: Vec<TextureSlot>,
}

/// The 64x32 textures in `folder` of `textures/entity/signs/`, in
/// `SIGN_WOOD_NAMES` order.
macro_rules! sign_textures {
    (@one $folder:literal, $wood:literal) => {
        &[resource_id!(concat!(
            "minecraft:textures/entity/signs/",
            $folder,
            $wood,
            ".png"
        ))]
    };
    ($folder:literal) => {
        &[
            sign_textures!(@one $folder, "oak"),
            sign_textures!(@one $folder, "spruce"),
            sign_textures!(@one $folder, "birch"),
            sign_textures!(@one $folder, "jungle"),
            sign_textures!(@one $folder, "acacia"),
            sign_textures!(@one $folder, "dark_oak"),
            sign_textures!(@one $folder, "mangrove"),
            sign_textures!(@one $folder, "cherry"),
            sign_textures!(@one $folder, "pale_oak"),
            sign_textures!(@one $folder, "bamboo"),
            sign_textures!(@one $folder, "crimson"),
            sign_textures!(@one $folder, "warped"),
        ]
    };
}

/// The block atlas's sprites drawn here, in [`AtlasSprite`] order.
const ATLAS_SPRITES: [ResourceId; 7] = [
    resource_id!("minecraft:textures/entity/conduit/base.png"),
    resource_id!("minecraft:textures/entity/conduit/cage.png"),
    resource_id!("minecraft:textures/entity/conduit/wind.png"),
    resource_id!("minecraft:textures/entity/conduit/wind_vertical.png"),
    resource_id!("minecraft:textures/entity/conduit/closed_eye.png"),
    resource_id!("minecraft:textures/entity/conduit/open_eye.png"),
    resource_id!("minecraft:textures/entity/bell/bell_body.png"),
];

const SIGN_TEXTURES: &[&[ResourceId]] = sign_textures!("");

/// `Sheets.BANNER_BASE`: the pole, bar and flag.
const BANNER_TEXTURES: &[&[ResourceId]] = &[&[resource_id!(
    "minecraft:textures/entity/banner/banner_base.png"
)]];

/// `Sheets.BANNER_PATTERN_BASE`'s `asset_id`: the layer in the banner's own
/// dye, under its patterns.
pub const BANNER_PATTERN_BASE: &str = "minecraft:base";

/// Where the banner pattern textures are, `Sheets.BANNER_MAPPER`'s
/// `entity/banner` under `textures/`.
pub(crate) const BANNER_PATTERN_DIR: &str = "textures/entity/banner";
/// `SkullBlockRenderer.SKIN_BY_TYPE`, in `SkullKind::ALL` order.
const SKULL_TEXTURES: &[&[ResourceId]] = &[
    &[SkullKind::Skeleton.texture()],
    &[SkullKind::WitherSkeleton.texture()],
    &[SkullKind::Player.texture()],
    &[SkullKind::Zombie.texture()],
    &[SkullKind::Creeper.texture()],
    &[SkullKind::Piglin.texture()],
    &[SkullKind::Dragon.texture()],
];

/// `Sheets.DECORATED_POT_BASE`: the neck and the top and bottom planes.
const DECORATED_POT_TEXTURES: &[&[ResourceId]] = &[&[resource_id!(
    "minecraft:textures/entity/decorated_pot/decorated_pot_base.png"
)]];

/// Where the decorated pot's side textures are, `Sheets.DECORATED_POT_MAPPER`'s
/// `entity/decorated_pot` under `textures/`.
const DECORATED_POT_DIR: &str = "textures/entity/decorated_pot";

/// `Sheets.DECORATED_POT_SIDE`: a side with no pattern.
const POT_SIDE_BLANK: &str = "minecraft:decorated_pot_side";
const HANGING_SIGN_TEXTURES: &[&[ResourceId]] = sign_textures!("hanging/");

/// A texture only the assets from before 26.2 have. From 26.2 a sign is a
/// block model, which the mesher draws.
const LEGACY_SIGN_TEXTURE: ResourceId = resource_id!("minecraft:textures/entity/signs/oak.png");

struct KindDef {
    kind: BlockEntityKind,
    models: Vec<BakedEntityModel>,
    tex_variants: &'static [&'static [ResourceId]],
    tex_size: u32,
}

/// Chest textures mirroring vanilla `Sheets.chooseSprite`: material-major with
/// [single, double-left, double-right] per material, so
/// `variant = material * 3 + type` and `variant % 3` is the model index.
/// Material order matches [`variant_for_block`]. Christmas only reskins the
/// normal material (vanilla `getChestMaterial` checks copper first), so copper
/// stages keep their look.
macro_rules! chest_textures {
    ($base:literal, copper) => {
        chest_textures!($base, "copper", "copper_exposed", "copper_weathered", "copper_oxidized")
    };
    ($($mat:literal),+ $(,)?) => {
        &[$(
            &[resource_id!(concat!("minecraft:textures/entity/chest/", $mat, ".png"))],
            &[resource_id!(concat!("minecraft:textures/entity/chest/", $mat, "_left.png"))],
            &[resource_id!(concat!("minecraft:textures/entity/chest/", $mat, "_right.png"))],
        )+]
    };
}

const CHEST_TEXTURES: &[&[ResourceId]] = chest_textures!("normal", copper);

const CHEST_XMAS_TEXTURES: &[&[ResourceId]] = chest_textures!("christmas", copper);

const TRAPPED_CHEST_TEXTURES: &[&[ResourceId]] = chest_textures!("trapped");

const ENDER_CHEST_TEXTURES: &[&[ResourceId]] =
    &[&[resource_id!("minecraft:textures/entity/chest/ender.png")]];

/// `CopperGolemOxidationLevels`' textures in [`weathering_stage`] order, the
/// second name the one assets from before 26.1 have. Each repeats per
/// [`STATUE_POSES`] entry, as a variant picks both its texture and its model.
const STATUE_TEXTURES: [&[ResourceId]; 4 * STATUE_POSES.len()] = {
    const STAGES: [&[ResourceId]; 4] = [
        &[resource_id!(
            "minecraft:textures/entity/copper_golem/copper_golem.png"
        )],
        &[
            resource_id!("minecraft:textures/entity/copper_golem/copper_golem_exposed.png"),
            resource_id!("minecraft:textures/entity/copper_golem/exposed_copper_golem.png"),
        ],
        &[
            resource_id!("minecraft:textures/entity/copper_golem/copper_golem_weathered.png"),
            resource_id!("minecraft:textures/entity/copper_golem/weathered_copper_golem.png"),
        ],
        &[
            resource_id!("minecraft:textures/entity/copper_golem/copper_golem_oxidized.png"),
            resource_id!("minecraft:textures/entity/copper_golem/oxidized_copper_golem.png"),
        ],
    ];
    let mut textures = [STAGES[0]; 4 * STATUE_POSES.len()];
    let mut variant = 0;
    while variant < textures.len() {
        textures[variant] = STAGES[variant / STATUE_POSES.len()];
        variant += 1;
    }
    textures
};

/// By dye id, then undyed.
pub(super) const SHULKER_TEXTURES: &[&[ResourceId]] = &[
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_white.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_orange.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_magenta.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_light_blue.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_yellow.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_lime.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_pink.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_gray.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_light_gray.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_cyan.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_purple.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_blue.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_brown.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_green.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_red.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker_black.png"
    )],
    &[resource_id!(
        "minecraft:textures/entity/shulker/shulker.png"
    )],
];

fn name_index(table: &[&str], name: &str) -> Option<u32> {
    table.iter().position(|&n| n == name).map(|i| i as u32)
}

/// The model an item draws with: its placement's, else its variant's.
fn placed_model<'a>(entry: &'a KindEntry, info: &BlockEntityRenderInfo) -> &'a BakedEntityModel {
    let model_index = info.placement.map_or(info.variant, |(model, _)| model);
    &entry.models[model_index as usize % entry.models.len()]
}

/// Where `model` goes for `info`, relative to `anchor`.
fn model_matrix(
    info: &BlockEntityRenderInfo,
    model: &BakedEntityModel,
    anchor: glam::DVec3,
) -> glam::Mat4 {
    let block_center = (info.pos.corner() - anchor + glam::DVec3::new(0.5, 0.0, 0.5)).as_vec3();
    match (info.placement, model.convention) {
        (Some((_, placement)), _) => block_matrix(info, anchor) * placement,
        // With the 180 yaw offset and the convention's baked-in flip
        // this reproduces vanilla's block-entity `scale(1,-1,-1)`.
        (None, ModelConvention::EntityYDown) => {
            glam::Mat4::from_translation(block_center)
                * glam::Mat4::from_rotation_y((180.0f32 - info.yaw).to_radians())
        }
        // Vanilla `ChestRenderer`: rotate by -facing.toYRot() about the
        // block center; coords are relative to the block's min corner.
        (None, ModelConvention::BlockYUp) => {
            glam::Mat4::from_translation(block_center)
                * glam::Mat4::from_rotation_y((-info.yaw).to_radians())
                * glam::Mat4::from_translation(glam::Vec3::new(-0.5, 0.0, -0.5))
        }
    }
}

/// One part's draw constants, the shared entity shader's push block: its
/// matrix, `tint`, no overlay, and no UV scroll at the entity cutoff.
fn push_part(
    pass: &mut rhi::backend::RenderPassEncoder,
    matrix: glam::Mat4,
    tint: [f32; 4],
    light: LightLevels,
) {
    let no_overlay = [0.0f32, 0.0, 0.0, 1.0];
    let uv_params = [0.0f32, 0.0, ENTITY_ALPHA_CUTOFF, light.lane()];
    let mut bytes = [0u8; 112];
    bytes[..64].copy_from_slice(bytemuck::cast_slice(&matrix.to_cols_array()));
    bytes[64..80].copy_from_slice(bytemuck::cast_slice(&tint));
    bytes[80..96].copy_from_slice(bytemuck::cast_slice(&no_overlay));
    bytes[96..112].copy_from_slice(bytemuck::cast_slice(&uv_params));
    pass.set_push_constants(rhi::ShaderStages::VERTEX, 0, &bytes);
}

/// How many of `model`'s parts take the kind's own texture: a decorated pot's
/// sides are drawn apart, each in its pattern's.
fn base_part_count(info: &BlockEntityRenderInfo, model: &BakedEntityModel) -> usize {
    if info.pot.is_some() {
        block_entity_model::POT_BASE_PARTS
    } else {
        model.part_ranges.len()
    }
}

/// The parts' pose: a chest's or shulker box's lid, a banner's flag, a
/// skull's jaw or ears, or a bell's swing.
fn part_anim(info: &BlockEntityRenderInfo, model: &BakedEntityModel) -> PartAnim {
    if let Some(rotation) = info.bell_rotation {
        return PartAnim {
            rotation: vec![(0, rotation)],
            ..Default::default()
        };
    }
    match (&info.banner, info.skull_animation) {
        (Some(banner), _) => flag_anim(model, banner.phase),
        (None, Some(animation)) => block_entity_model::skull_pose(model, animation),
        (None, None) => lid_anim(info.kind, info.lid_open),
    }
}

fn flag_part(model: &BakedEntityModel) -> Option<usize> {
    block_entity_model::part_named(model, block_entity_model::BANNER_FLAG)
}

/// `BannerFlagModel.setupAnim`: the flag swings on its top edge.
pub(crate) fn flag_anim(model: &BakedEntityModel, phase: f32) -> PartAnim {
    use std::f32::consts::PI;

    let Some(flag) = flag_part(model) else {
        return PartAnim::default();
    };
    let x_rot = (-0.0125 + 0.01 * crate::physics::movement::mth_cos(PI * 2.0 * phase)) * PI;
    PartAnim {
        rotation: vec![(flag, glam::Vec3::new(x_rot, 0.0, 0.0))],
        ..Default::default()
    }
}

/// Build a [`PartAnim`] applying chest/shulker lid motion. `openness` is the
/// raw [0, 1] value; vanilla applies cubic easing so the lid decelerates as it
/// approaches the open or closed extreme.
fn lid_anim(kind: BlockEntityKind, openness: f32) -> PartAnim {
    if openness <= 0.0 {
        return PartAnim::default();
    }
    let inv = 1.0 - openness;
    let eased = 1.0 - inv * inv * inv;
    match kind {
        BlockEntityKind::Chest | BlockEntityKind::TrappedChest | BlockEntityKind::EnderChest => {
            // Parts are [bottom, lid, lock]; lid and lock swing together.
            let rot = glam::Vec3::new(-eased * std::f32::consts::FRAC_PI_2, 0.0, 0.0);
            PartAnim {
                rotation: vec![(1, rot), (2, rot)],
                ..Default::default()
            }
        }
        BlockEntityKind::ShulkerBox => PartAnim {
            rotation: vec![(0, glam::Vec3::new(0.0, eased * 270.0f32.to_radians(), 0.0))],
            translation: vec![(0, glam::Vec3::new(0.0, -eased * 8.0, 0.0))],
            ..Default::default()
        },
        _ => PartAnim::default(),
    }
}

/// A copper block's `WeatheringCopper.WeatherState`; waxing keeps the stage.
fn weathering_stage(name: &str) -> u32 {
    let name = name.strip_prefix("waxed_").unwrap_or(name);
    ["exposed_", "weathered_", "oxidized_"]
        .iter()
        .position(|stage| name.starts_with(stage))
        .map_or(0, |i| i as u32 + 1)
}

pub fn variant_for_block(
    kind: BlockEntityKind,
    name: &str,
    props: &crate::world::block::PropMap,
) -> u32 {
    match kind {
        // Ender chests have no `type` property and fall through to 0.
        BlockEntityKind::Chest | BlockEntityKind::TrappedChest => {
            let ty = match props.get("type") {
                Some("left") => 1,
                Some("right") => 2,
                _ => 0,
            };
            let material = if name.ends_with("copper_chest") {
                1 + weathering_stage(name)
            } else {
                0
            };
            material * 3 + ty
        }
        BlockEntityKind::CopperGolemStatue => {
            let pose = props
                .get("copper_golem_pose")
                .and_then(|pose| name_index(&STATUE_POSES, pose))
                .unwrap_or(0);
            weathering_stage(name) * STATUE_POSES.len() as u32 + pose
        }
        BlockEntityKind::ShulkerBox => name
            .strip_suffix("_shulker_box")
            .and_then(|s| name_index(&DYE_COLOR_NAMES, s))
            .unwrap_or(16),
        BlockEntityKind::Sign | BlockEntityKind::HangingSign => {
            crate::world::block_entity::SignBlock::of(name, props)
                .map_or(0, |sign| sign.wood as u32)
        }
        BlockEntityKind::Skull => SkullKind::from_block(name).map_or(0, |(kind, _)| kind.index()),
        _ => 0,
    }
}

/// XZ offset from a double-chest half to its partner. `type=left` connects at
/// `facing.getClockWise()`, `type=right` at `getCounterClockWise()` (vanilla
/// `ChestBlock.getConnectedDirection`).
pub fn chest_partner_offset(facing: &str, chest_type: &str) -> Option<(i32, i32)> {
    let clockwise = match facing {
        "north" => (1, 0),
        "east" => (0, 1),
        "south" => (-1, 0),
        "west" => (0, -1),
        _ => return None,
    };
    match chest_type {
        "left" => Some(clockwise),
        "right" => Some((-clockwise.0, -clockwise.1)),
        _ => None,
    }
}

/// Values mirror vanilla's `direction.toYRot()`; the draw code applies
/// `rotY(180 - yaw)` for y-down models and `rotY(-yaw)` for y-up ones.
pub fn yaw_for_block(kind: BlockEntityKind, props: &crate::world::block::PropMap) -> f32 {
    match kind {
        BlockEntityKind::Chest
        | BlockEntityKind::TrappedChest
        | BlockEntityKind::EnderChest
        | BlockEntityKind::CopperGolemStatue
        | BlockEntityKind::ShulkerBox => match props.get("facing") {
            Some("south") => 0.0,
            Some("west") => 90.0,
            Some("north") => 180.0,
            Some("east") => 270.0,
            _ => 0.0,
        },
        _ => 0.0,
    }
}

/// Vanilla swaps chest textures for the christmas set on Dec 24-26 (local
/// date), decided once at renderer construction. The check runs before the
/// trapped-chest one there, so trapped chests turn christmas too; ender and
/// copper chests never do.
fn is_christmas() -> bool {
    let now = time::OffsetDateTime::now_local().unwrap_or_else(|_| time::OffsetDateTime::now_utc());
    now.month() == time::Month::December && (24..=26).contains(&now.day())
}

fn kind_definitions(resources: &dyn ResourceManager) -> Vec<KindDef> {
    let legacy_signs = matches!(resources.get_resource(&LEGACY_SIGN_TEXTURE), Ok(Some(_)));
    let mut defs = base_kind_definitions();
    if legacy_signs {
        defs.push(KindDef {
            kind: BlockEntityKind::Sign,
            models: block_entity_model::bake_sign_models(),
            tex_variants: SIGN_TEXTURES,
            tex_size: 64,
        });
        defs.push(KindDef {
            kind: BlockEntityKind::HangingSign,
            models: block_entity_model::bake_hanging_sign_models(),
            tex_variants: HANGING_SIGN_TEXTURES,
            tex_size: 64,
        });
    }
    defs
}

fn base_kind_definitions() -> Vec<KindDef> {
    let xmas = is_christmas();
    let chest_models = block_entity_model::bake_chest_models();
    // Ender chests have no double form; only the single model applies.
    let ender_models = vec![chest_models[0].clone()];
    vec![
        KindDef {
            kind: BlockEntityKind::CopperGolemStatue,
            models: (0..STATUE_POSES.len())
                .map(bake_copper_golem_statue_model)
                .collect(),
            tex_variants: &STATUE_TEXTURES,
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::Chest,
            models: chest_models.clone(),
            tex_variants: if xmas {
                CHEST_XMAS_TEXTURES
            } else {
                CHEST_TEXTURES
            },
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::TrappedChest,
            models: chest_models,
            tex_variants: if xmas {
                CHEST_XMAS_TEXTURES
            } else {
                TRAPPED_CHEST_TEXTURES
            },
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::EnderChest,
            models: ender_models,
            tex_variants: ENDER_CHEST_TEXTURES,
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::ShulkerBox,
            models: vec![crate::renderer::entity_model::bake_shulker_box_model()],
            tex_variants: SHULKER_TEXTURES,
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::Skull,
            models: SkullKind::ALL
                .map(block_entity_model::bake_skull_model)
                .into(),
            tex_variants: SKULL_TEXTURES,
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::Conduit,
            models: block_entity_model::bake_conduit_models().into(),
            // Drawn from `atlas_sprites`.
            tex_variants: &[],
            tex_size: 16,
        },
        KindDef {
            kind: BlockEntityKind::Bell,
            models: vec![block_entity_model::bake_bell_model()],
            tex_variants: &[],
            tex_size: 32,
        },
        KindDef {
            kind: BlockEntityKind::Banner,
            models: block_entity_model::bake_banner_models().into(),
            tex_variants: BANNER_TEXTURES,
            tex_size: 64,
        },
        KindDef {
            kind: BlockEntityKind::DecoratedPot,
            models: vec![block_entity_model::bake_decorated_pot_model()],
            tex_variants: DECORATED_POT_TEXTURES,
            tex_size: 32,
        },
    ]
}

pub struct BlockEntityPipeline {
    pipeline: rhi::backend::RenderPipeline,
    /// `RenderPipelines.BANNER_PATTERN`: blended, no depth write.
    pattern_pipeline: rhi::backend::RenderPipeline,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// The shared [`Lightmap`]'s group, set 2.
    lightmap_set: rhi::backend::BindGroup,
    /// A shader pack's `gbuffers_block`, drawn with while set; the texture
    /// binds at set 3.
    pub pack_binding: Option<super::shaderpack::PackBinding>,
    texture_sampler: rhi::backend::Sampler,
    /// The block atlas's sampler, for `atlas_sprites`.
    mipped_sampler: rhi::backend::Sampler,
    entries: HashMap<BlockEntityKind, KindEntry>,
    /// By [`AtlasSprite`].
    atlas_sprites: [SpriteSlots; 7],
    /// Banner pattern textures by `asset_id`.
    banner_patterns: HashMap<String, TextureSlot>,
    /// Player heads' skins by head key, drawn in place of the default skin.
    head_skins: HashMap<String, TextureSlot>,
    /// The decorated pot's side textures by `asset_id`.
    pot_sides: HashMap<String, TextureSlot>,
}

impl BlockEntityPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        resources: &dyn ResourceManager,
        lightmap: &Lightmap,
    ) -> Self {
        let camera_layout = rhi::backend::create_bind_group_layout(device, util::VERTEX_UNIFORM);
        let texture_layout = rhi::backend::create_bind_group_layout(device, util::FRAGMENT_TEXTURE);
        let pipeline_layout = rhi::backend::create_pipeline_layout(
            device,
            &[camera_layout, texture_layout, lightmap.layout],
            Some(rhi::PushConstants {
                visibility: rhi::ShaderStages::VERTEX,
                size: 112,
            }),
        );

        let [pipeline, pattern_pipeline] = create_pipelines(device, targets, pipeline_layout);

        let defs = kind_definitions(resources);

        let (camera_sets, camera_buffers) = util::create_uniform_sets(
            device,
            camera_layout,
            size_of::<CameraUniform>() as u64,
            "block_entity_camera_uniform",
        );

        let texture_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let mipped_sampler = rhi::backend::create_sampler(
            device,
            &rhi::SamplerDesc::NEAREST.with_mips(MAX_MIP_LEVEL + 1),
        );

        let mut entries = HashMap::new();
        let mut pending_uploads: Vec<util::PendingImageUpload> = Vec::new();
        let mut staging_to_free: Vec<rhi::backend::Buffer> = Vec::new();
        for def in defs {
            let entry = build_entry(
                device,
                texture_layout,
                texture_sampler,
                resources,
                def.models,
                def.tex_variants,
                def.tex_size,
                &mut pending_uploads,
                &mut staging_to_free,
            );
            entries.insert(def.kind, entry);
        }
        let mut texture_set = |dir| {
            entity_texture_ids(resources, dir)
                .into_iter()
                .map(|(asset_id, id)| {
                    let slot = build_texture_slot(
                        device,
                        texture_layout,
                        texture_sampler,
                        resources,
                        &[id],
                        64,
                        &mut pending_uploads,
                        &mut staging_to_free,
                    );
                    (asset_id, slot)
                })
                .collect::<HashMap<_, _>>()
        };
        let banner_patterns = texture_set(BANNER_PATTERN_DIR);
        let pot_sides = texture_set(DECORATED_POT_DIR);

        let atlas_sprites = ATLAS_SPRITES.map(|id| {
            build_sprite_slots(
                device,
                texture_layout,
                mipped_sampler,
                resources,
                &id,
                &mut pending_uploads,
                &mut staging_to_free,
            )
        });

        util::upload_images_batched(device, &pending_uploads);

        util::destroy_buffers(device, &mut staging_to_free);

        Self {
            pipeline,
            pattern_pipeline,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            camera_buffers,
            lightmap_set: lightmap.group,
            pack_binding: None,
            texture_sampler,
            mipped_sampler,
            entries,
            atlas_sprites,
            banner_patterns,
            head_skins: HashMap::new(),
            pot_sides,
        }
    }

    pub fn has_head_skin(&self, key: &str) -> bool {
        self.head_skins.contains_key(key)
    }

    /// Uploads the 64x64 skins of `heads` not held yet and frees the ones no
    /// longer among them.
    pub fn sync_head_skins<'a>(
        &mut self,
        device: &rhi::backend::Device,
        heads: impl IntoIterator<Item = (&'a str, &'a [u8])>,
    ) {
        let dropped = util::sync_keyed(&mut self.head_skins, heads, |pixels| {
            let texture =
                util::create_sampled_texture(device, "block_entity_head_skin", pixels, 64, 64);
            let set = util::create_texture_group(
                device,
                self.texture_layout,
                texture.handle(),
                self.texture_sampler,
            );
            TextureSlot { texture, set }
        });
        if !dropped.is_empty() {
            device.wait_idle();
        }
        for mut slot in dropped {
            slot.destroy(device);
        }
    }

    /// The block atlas's `cycleAnimationFrames`, for the sprites drawn here.
    pub fn tick_animations(&mut self) {
        for sprite in &mut self.atlas_sprites {
            sprite.playback.tick();
        }
    }

    pub fn hold_animations(&mut self) {
        for sprite in &mut self.atlas_sprites {
            sprite.playback.hold();
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    pub fn draw(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        anchor: glam::DVec3,
        items: &[BlockEntityRenderInfo],
    ) {
        if items.is_empty() {
            return;
        }

        let pipeline = self
            .pack_binding
            .map_or(self.pipeline, |pack| pack.pipeline);
        pass.set_pipeline(&pipeline);

        let mut bound_entry: *const KindEntry = std::ptr::null();
        let mut bound_set = rhi::backend::BindGroup::default();

        for info in items {
            let Some(entry) = self.entries.get(&info.kind) else {
                continue;
            };
            let entry_ptr: *const KindEntry = entry;
            if bound_entry != entry_ptr {
                pass.set_vertex_buffer(0, entry.vertex_buffer.handle());
                bound_entry = entry_ptr;
                bound_set = rhi::backend::BindGroup::default();
            }
            if let Some(conduit) = &info.conduit {
                self.draw_conduit(pass, frame, anchor, entry, info, conduit);
                bound_set = rhi::backend::BindGroup::default();
                continue;
            }
            let slot = if info.kind == BlockEntityKind::Bell {
                self.atlas_sprites[AtlasSprite::BellBody as usize].shown()
            } else {
                let variant_idx =
                    (info.variant as usize).min(entry.textures.len().saturating_sub(1));
                info.head_skin
                    .as_ref()
                    .and_then(|key| self.head_skins.get(key))
                    .unwrap_or_else(|| &entry.textures[variant_idx])
            };
            if bound_set != slot.set {
                self.bind_texture(pass, frame, slot.set);
                bound_set = slot.set;
            }

            let model = placed_model(entry, info);
            let model_mat = model_matrix(info, model, anchor);
            let part_transforms = model.compute_part_transforms(&part_anim(info, model));
            let drawn = base_part_count(info, model);
            for (i, &(start, count)) in model.part_ranges.iter().enumerate().take(drawn) {
                if count > 0 {
                    push_part(pass, model_mat * part_transforms[i], WHITE_TINT, info.light);
                    pass.draw(count, 1, start, 0);
                }
            }
        }
        self.draw_pot_sides(pass, frame, anchor, items);
        self.draw_banner_patterns(pass, frame, anchor, items);
    }

    /// `ConduitRenderer.submit`.
    fn draw_conduit(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        anchor: glam::DVec3,
        entry: &KindEntry,
        info: &BlockEntityRenderInfo,
        conduit: &ConduitRender,
    ) {
        let block = block_matrix(info, anchor);
        for part in conduit_parts(conduit) {
            let (start, count) = entry.models[part.model as usize].part_ranges[0];
            let sprite = &self.atlas_sprites[part.texture as usize];
            self.bind_texture(pass, frame, sprite.shown().set);
            push_part(pass, block * part.matrix, WHITE_TINT, info.light);
            pass.draw(count, 1, start, 0);
        }
    }

    /// `DecoratedPotRenderer.submit`: each side in its pattern's texture.
    fn draw_pot_sides(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        anchor: glam::DVec3,
        items: &[BlockEntityRenderInfo],
    ) {
        let Some(entry) = self.entries.get(&BlockEntityKind::DecoratedPot) else {
            return;
        };
        for (info, pot) in items
            .iter()
            .filter_map(|info| Some((info, info.pot.as_ref()?)))
        {
            let model = placed_model(entry, info);
            let model_mat = model_matrix(info, model, anchor);
            let transforms = model.compute_part_transforms(&PartAnim::default());
            pass.set_vertex_buffer(0, entry.vertex_buffer.handle());
            for (side, asset_id) in pot.sides.iter().enumerate() {
                let part = block_entity_model::POT_BASE_PARTS + side;
                let Some(slot) = self
                    .pot_sides
                    .get(asset_id.as_deref().unwrap_or(POT_SIDE_BLANK))
                    .or_else(|| self.pot_sides.get(POT_SIDE_BLANK))
                else {
                    continue;
                };
                let (start, count) = model.part_ranges[part];
                self.bind_texture(pass, frame, slot.set);
                push_part(pass, model_mat * transforms[part], WHITE_TINT, info.light);
                pass.draw(count, 1, start, 0);
            }
        }
    }

    /// `BannerRenderer.submitPatterns`: each layer redraws the flag in its
    /// pattern's mask and dye, blended over the layers before it.
    fn draw_banner_patterns(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        anchor: glam::DVec3,
        items: &[BlockEntityRenderInfo],
    ) {
        let Some(entry) = self.entries.get(&BlockEntityKind::Banner) else {
            return;
        };
        let mut banners = items
            .iter()
            .filter_map(|info| Some((info, info.banner.as_ref()?)))
            .peekable();
        if banners.peek().is_none() {
            return;
        }
        // A shader pack's block program draws them too.
        let pipeline = self
            .pack_binding
            .map_or(self.pattern_pipeline, |pack| pack.pipeline);
        pass.set_pipeline(&pipeline);
        pass.set_vertex_buffer(0, entry.vertex_buffer.handle());
        for (info, banner) in banners {
            let model = placed_model(entry, info);
            let Some(flag) = flag_part(model) else {
                continue;
            };
            let (start, count) = model.part_ranges[flag];
            let flag_mat = model_matrix(info, model, anchor)
                * model.compute_part_transforms(&part_anim(info, model))[flag];
            for (asset_id, tint) in &banner.layers {
                let Some(slot) = self.banner_patterns.get(asset_id) else {
                    continue;
                };
                self.bind_texture(pass, frame, slot.set);
                push_part(pass, flag_mat, *tint, info.light);
                pass.draw(count, 1, start, 0);
            }
        }
    }

    /// Binds the camera, `set`'s texture and the lightmap, or a shader
    /// pack's own sets with `set` as its texture.
    fn bind_texture(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        set: rhi::backend::BindGroup,
    ) {
        match &self.pack_binding {
            Some(pack) => {
                pass.set_bind_groups(0, &pack.sets);
                pass.set_bind_group(3, set);
            }
            None => pass.set_bind_groups(0, &[self.camera_sets[frame], set, self.lightmap_set]),
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pattern_pipeline.destroy(device);
        [self.pipeline, self.pattern_pipeline] =
            create_pipelines(device, targets, self.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        util::destroy_buffers(device, &mut self.camera_buffers);
        self.texture_sampler.destroy(device);
        self.mipped_sampler.destroy(device);
        for entry in self.entries.values_mut() {
            std::mem::take(&mut entry.vertex_buffer).destroy(device);
            for slot in entry.textures.iter_mut() {
                slot.destroy(device);
            }
        }
        for slot in self
            .banner_patterns
            .values_mut()
            .chain(self.pot_sides.values_mut())
            .chain(self.atlas_sprites.iter_mut().flat_map(|s| &mut s.frames))
        {
            slot.destroy(device);
        }
        self.sync_head_skins(device, []);

        self.pipeline.destroy(device);
        self.pattern_pipeline.destroy(device);
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// The opaque pipeline and the banner patterns' blended one.
fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 2] {
    [BlendMode::Opaque, BlendMode::Translucent]
        .map(|blend| create_pipeline(device, targets, layout, blend, ModelInput::PushConstant))
}

/// Every texture under `dir`, by the `asset_id` that names it
/// (`Sheets.getBannerSprite`, `Sheets.DECORATED_POT_MAPPER`).
pub(crate) fn entity_texture_ids(
    resources: &dyn ResourceManager,
    dir: &str,
) -> Vec<(String, ResourceId)> {
    let prefix = format!("{dir}/");
    match resources.list_resources(dir, &|id| id.path().ends_with(".png")) {
        Ok(entries) => entries
            .into_keys()
            .filter_map(|id| {
                let name = id.path().strip_prefix(&prefix)?.strip_suffix(".png")?;
                Some((format!("{}:{name}", id.namespace()), id))
            })
            .collect(),
        Err(error) => {
            tracing::warn!("Failed to list {dir} textures: {error}");
            Vec::new()
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn build_entry(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    mut models: Vec<BakedEntityModel>,
    tex_variants: &[&[ResourceId]],
    fallback_tex_size: u32,
    pending_uploads: &mut Vec<util::PendingImageUpload>,
    staging_to_free: &mut Vec<rhi::backend::Buffer>,
) -> KindEntry {
    let mut all_vertices: Vec<EntityVertex> = Vec::new();
    for model in &mut models {
        let base = all_vertices.len() as u32;
        all_vertices.append(&mut model.vertices);
        for range in &mut model.part_ranges {
            range.0 += base;
        }
    }
    let vertex_buffer = rhi::backend::Buffer::with_data(
        device,
        "block_entity_vertices",
        bytemuck::cast_slice(&all_vertices),
        rhi::BufferUsages::VERTEX,
    );

    let textures = tex_variants
        .iter()
        .map(|ids| {
            build_texture_slot(
                device,
                texture_layout,
                texture_sampler,
                resources,
                ids,
                fallback_tex_size,
                pending_uploads,
                staging_to_free,
            )
        })
        .collect();

    KindEntry {
        models,
        vertex_buffer,
        textures,
    }
}

#[allow(clippy::too_many_arguments)]
fn build_texture_slot(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    keys: &[ResourceId],
    fallback_tex_size: u32,
    pending_uploads: &mut Vec<util::PendingImageUpload>,
    staging_to_free: &mut Vec<rhi::backend::Buffer>,
) -> TextureSlot {
    let (pixels, width, height) = keys
        .iter()
        .find_map(|key| util::load_asset_png(resources, key))
        .unwrap_or_else(|| {
            tracing::warn!("Failed to load BE texture {:?}, using fallback", keys);
            fallback_texture(fallback_tex_size)
        });

    upload_texture_slot(
        device,
        texture_layout,
        texture_sampler,
        (width, height),
        &[pixels],
        pending_uploads,
        staging_to_free,
    )
}

/// The sprite `id` as the block atlas has it, or the fallback texture.
fn build_sprite_slots(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    mipped_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    id: &ResourceId,
    pending_uploads: &mut Vec<util::PendingImageUpload>,
    staging_to_free: &mut Vec<rhi::backend::Buffer>,
) -> SpriteSlots {
    let sprite = MippedSprite::load(resources, id).unwrap_or_else(|| {
        tracing::warn!("Failed to load BE sprite {id}, using fallback");
        let (pixels, width, height) = fallback_texture(16);
        MippedSprite {
            size: (width, height),
            frames: vec![vec![pixels]],
            playback: SpritePlayback::still(),
        }
    });
    let frames = sprite
        .frames
        .iter()
        .map(|levels| {
            upload_texture_slot(
                device,
                texture_layout,
                mipped_sampler,
                sprite.size,
                levels,
                pending_uploads,
                staging_to_free,
            )
        })
        .collect();
    SpriteSlots {
        frames,
        playback: sprite.playback,
    }
}

/// A texture of mip `levels`, level 0 first.
fn upload_texture_slot(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    sampler: rhi::backend::Sampler,
    (width, height): (u32, u32),
    levels: &[Vec<u8>],
    pending_uploads: &mut Vec<util::PendingImageUpload>,
    staging_to_free: &mut Vec<rhi::backend::Buffer>,
) -> TextureSlot {
    let mip_levels = levels.len() as u32;
    let pixels = levels.concat();
    let texture = rhi::backend::Texture::new(
        device,
        &rhi::TextureDesc {
            mip_levels,
            ..util::sampled_texture_desc("block_entity_texture", width, height)
        },
    );
    let staging = rhi::backend::Buffer::with_data(
        device,
        "block_entity_texture_staging",
        &pixels,
        rhi::BufferUsages::COPY_SRC,
    );
    pending_uploads.push(util::PendingImageUpload {
        staging_buffer: staging.handle(),
        staging_size: pixels.len() as u64,
        image: texture.handle(),
        width,
        height,
        mip_levels,
    });
    staging_to_free.push(staging);

    let set = util::create_texture_group(device, texture_layout, texture.handle(), sampler);

    TextureSlot { texture, set }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::world::block::PropMap;

    #[test]
    fn a_statue_picks_its_pose_model_and_its_stage_texture() {
        let props = PropMap::from_pairs(vec![("copper_golem_pose", "running"), ("facing", "east")]);
        let kind = BlockEntityKind::CopperGolemStatue;
        let variant = variant_for_block(kind, "waxed_weathered_copper_golem_statue", &props);
        assert_eq!(variant as usize % STATUE_POSES.len(), 2);
        assert_eq!(
            STATUE_TEXTURES[variant as usize],
            &[
                resource_id!("minecraft:textures/entity/copper_golem/copper_golem_weathered.png"),
                resource_id!("minecraft:textures/entity/copper_golem/weathered_copper_golem.png"),
            ]
        );
        assert_eq!(yaw_for_block(kind, &props), 270.0);
    }

    #[test]
    fn a_copper_chest_picks_its_stage_s_row() {
        let props = PropMap::from_pairs(vec![("type", "right")]);
        let variant = |name| variant_for_block(BlockEntityKind::Chest, name, &props);
        assert_eq!(variant("chest"), 2);
        assert_eq!(variant("copper_chest"), 5);
        assert_eq!(variant("waxed_copper_chest"), 5);
        assert_eq!(variant("exposed_copper_chest"), 8);
        assert_eq!(variant("waxed_oxidized_copper_chest"), 14);
    }
}
