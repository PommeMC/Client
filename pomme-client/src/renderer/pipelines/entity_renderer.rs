use std::collections::HashMap;
use std::f32::consts::{FRAC_PI_2, FRAC_PI_6, PI};
use std::sync::Arc;

use pomme_item::ItemStack;
use pomme_item::components::{DyedColor, EquipmentSlot, Equippable, SwingAnimationType};
use pomme_registry::builtin::{EntityKind, ItemKind};
use serde::Deserialize;

use crate::entity::components::Position;
use crate::entity::dimensions;
use crate::entity::minecart::MINECART_KINDS;
use crate::player::default_skin;
use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::block_lighter::{LightLevels, NO_CARDINAL_LIGHTING, UNLIT_LANE};
use crate::renderer::entity_model::{
    ArmPose, AvatarPose, BakedEntityModel, EntityVertex, PartAnim, WalkPose,
};
use crate::renderer::pipelines::glint::{
    ARMOR_GLINT, NO_ENTITY_GLINT, SOLID_ENTITY_GLINT, has_foil,
};
use crate::renderer::pipelines::held_item;
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::pipelines::shaderpack::PackGeometry;
use crate::renderer::rhi::{self, VertexFormat};
use crate::renderer::{entity_model, shader, util};
use crate::resources::managers::ResourceManager;
use crate::resources::{ResourceContent, ResourceId, resource_id};
use crate::world::block::BedDirection;
use crate::world::block::item_model::DisplayContext;

pub const MAX_OVERLAYS: usize = 5;

fn flip_degrees(kind: EntityKind) -> f32 {
    match kind {
        EntityKind::Spider
        | EntityKind::CaveSpider
        | EntityKind::Endermite
        | EntityKind::Silverfish => 180.0,
        _ => 90.0,
    }
}

fn death_fall_degrees(death_time: f32, kind: EntityKind) -> f32 {
    if death_time <= 0.0 || matches!(kind, EntityKind::Squid | EntityKind::GlowSquid) {
        return 0.0;
    }
    (((death_time - 1.0) / 20.0 * 1.6).sqrt()).min(1.0) * flip_degrees(kind)
}

/// Per-frame instance buffer capacity, in (entity, part) draws. Far above any
/// realistic on-screen entity count; excess is dropped with a warning.
const MAX_INSTANCES: usize = 16384;
const MAX_PLAYER_SKINS: usize = 128;

/// Per-instance data for one (entity, part) draw, fed as instance-rate vertex
/// attributes (binding 1) — the four model-matrix columns, tint, overlay,
/// uv scroll, alpha cutoff and light lane, and the glint.
#[repr(C)]
#[derive(Copy, Clone, bytemuck::Pod, bytemuck::Zeroable)]
struct EntityInstance {
    model: [[f32; 4]; 4],
    tint: [f32; 4],
    overlay_color: [f32; 4],
    uv_params: [f32; 4],
    /// `glint::SOLID_ENTITY_GLINT`, `ARMOR_GLINT` or none.
    glint: [f32; 4],
}

#[derive(Clone, Debug)]
pub struct ArmorRenderInfo {
    pub asset_id: Arc<str>,
    pub dyed_color: Option<u32>,
    /// `ItemStack.hasFoil`.
    pub foil: bool,
}

pub fn armor_render_info(item: Option<&ItemStack>, slot: EquipmentSlot) -> Option<ArmorRenderInfo> {
    let item = item?;
    if item.component::<Equippable>()?.slot != slot {
        return None;
    }
    equipment_render_info(item)
}

/// The stack's equipment asset and dye, whatever its `Equippable` slot
/// (vanilla `LlamaDecorLayer` checks only `assetId().isPresent()`).
pub fn equipment_render_info(item: &ItemStack) -> Option<ArmorRenderInfo> {
    let equippable = item.component::<Equippable>()?;
    let asset_id = equippable.asset_id.as_ref()?.to_string().into();
    let dyed_color = item
        .component::<DyedColor>()
        .map(|color| color.rgb as u32 & 0x00ff_ffff);
    Some(ArmorRenderInfo {
        asset_id,
        dyed_color,
        foil: item.as_present().is_some_and(has_foil),
    })
}

/// Vanilla `LlamaDecorLayer`: an equipment asset's `llama_body` layers on
/// the decor model, whose chests show with the base model's.
#[derive(Clone, Debug)]
pub struct LlamaDecor {
    pub equipment: ArmorRenderInfo,
    pub has_chest: bool,
}

/// Whether `kind`'s renderer has vanilla's `WingsLayer`: players, armor
/// stands and every `HumanoidMobRenderer`.
fn wears_wings(kind: EntityKind) -> bool {
    matches!(
        kind,
        EntityKind::Player
            | EntityKind::ArmorStand
            | EntityKind::Zombie
            | EntityKind::Husk
            | EntityKind::Drowned
            | EntityKind::ZombieVillager
            | EntityKind::Skeleton
            | EntityKind::Stray
            | EntityKind::Bogged
            | EntityKind::Parched
            | EntityKind::WitherSkeleton
            | EntityKind::Piglin
            | EntityKind::PiglinBrute
            | EntityKind::ZombifiedPiglin
    )
}

/// Armor slots in `EntityRenderInfo::armor` order.
pub const ARMOR_SLOTS: [EquipmentSlot; 4] = [
    EquipmentSlot::Head,
    EquipmentSlot::Chest,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
];
const CHEST_SLOT: usize = 1;
const LEGS_SLOT: usize = 2;
/// Vanilla `HumanoidArmorLayer.submit` order: chest, legs, feet, head.
pub(crate) const ARMOR_SUBMIT_ORDER: [usize; 4] = [CHEST_SLOT, LEGS_SLOT, 3, 0];

pub fn armor_render_infos(items: &[ItemStack]) -> [Option<ArmorRenderInfo>; 4] {
    std::array::from_fn(|i| armor_render_info(items.get(i), ARMOR_SLOTS[i]))
}

/// A glider's render state: `AvatarRenderState`'s flight data and
/// `HumanoidRenderState.speedValue`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FallFlyingPose {
    /// `fallFlyingTimeInTicks`.
    pub ticks: f32,
    /// `flyingYRot`, radians: from where the glider looks to where it moves,
    /// when both are off vertical.
    pub y_rot: Option<f32>,
    /// What the limbs' swing is divided by.
    pub speed_value: f32,
}

impl FallFlyingPose {
    /// `AvatarRenderer.extractFlightData` and `extractHumanoidRenderState`,
    /// for a glider looking at the interpolated `x_rot_deg`, `y_rot_deg`.
    pub fn new(
        fall_fly_ticks: u32,
        partial_tick: f32,
        (x_rot_deg, y_rot_deg): (f32, f32),
        prev_velocity: glam::DVec3,
        velocity: glam::DVec3,
    ) -> Self {
        let look = crate::physics::movement::view_vector(x_rot_deg, y_rot_deg);
        // `Vec3.lerp`.
        let movement = prev_velocity + (velocity - prev_velocity) * f64::from(partial_tick);
        let horizontal = |v: glam::DVec3| glam::DVec3::new(v.x, 0.0, v.z);
        let min = f64::from(1.0e-5_f32);
        let y_rot = (horizontal(movement).length_squared() > min
            && horizontal(look).length_squared() > min)
            .then(|| {
                let dot = horizontal(movement)
                    .normalize()
                    .dot(horizontal(look).normalize());
                let sign = movement.x * look.z - movement.z * look.x;
                // `Math.signum`, which is 0 for 0.
                let signum = if sign == 0.0 { 0.0 } else { sign.signum() };
                (signum * dot.abs().min(1.0).acos()) as f32
            });
        let speed_value = (velocity.length_squared() as f32) / 0.2;
        Self {
            ticks: fall_fly_ticks as f32 + partial_tick,
            y_rot,
            speed_value: (speed_value * speed_value * speed_value).max(1.0),
        }
    }

    /// `AvatarRenderState.fallFlyingScale`.
    pub fn scale(self) -> f32 {
        (self.ticks * self.ticks / 100.0).clamp(0.0, 1.0)
    }
}

#[derive(Clone)]
pub struct EntityRenderInfo {
    pub position: Position,
    pub head_x_rot_deg: f32,
    pub head_y_rot_deg: f32,
    pub body_y_rot_deg: f32,
    pub is_sleeping: bool,
    /// The bed's facing; `None` when no bed can be resolved.
    pub sleeping_direction: Option<BedDirection>,
    /// Standing-pose eye height used by LivingEntityRenderer's sleeping offset.
    pub sleeping_eye_height: f32,
    pub is_baby: bool,
    /// A player's `PlayerModelPart` mask: which overlay layers draw.
    pub skin_parts: u8,
    pub is_crouching: bool,
    /// Gliding on an elytra (`HumanoidRenderState.isFallFlying`).
    pub fall_flying: Option<FallFlyingPose>,
    /// `HumanoidRenderState.elytraRotX`, `Y` and `Z`.
    pub elytra_rot: glam::Vec3,
    pub walk_anim_pos: f32,
    pub walk_anim_speed: f32,
    pub entity_kind: EntityKind,
    pub player_uuid: Option<uuid::Uuid>,
    /// Indexed like [`ARMOR_SLOTS`].
    pub armor: [Option<ArmorRenderInfo>; 4],
    /// Vanilla `ArmedEntityRenderState`'s right then left hand items.
    pub held_items: [Option<pomme_item::ItemStackData>; 2],
    /// The main arm, which the layers drawing only the main hand item need.
    pub left_handed: bool,
    /// The body shines, as a thrown trident's does (`ThrownTrident.isFoil`).
    pub foil: bool,
    /// The block its block layer draws.
    pub layer_block: Option<pomme_block::BlockState>,
    pub variant_index: u32,
    pub overlay_tints: [Option<[f32; 4]>; MAX_OVERLAYS],
    /// Per-slot overlay texture variant (villager type/profession/level).
    pub overlay_variants: [u32; MAX_OVERLAYS],
    /// Villager head-shake (unhappy counter > 0).
    pub is_unhappy: bool,
    pub head_y_offset: f32,
    pub head_x_rot_deg_override: Option<f32>,
    pub has_red_overlay: bool,
    /// `LivingEntityRenderer.getWhiteOverlayProgress`.
    pub white_overlay_progress: f32,
    pub rowing_time_left: f32,
    pub rowing_time_right: f32,
    pub death_time: f32,
    /// Mob is targeting/attacking — raises zombie/skeleton arms.
    pub aggressive: bool,
    /// Chicken wing-flap phase and 0..1 amplitude, interpolated.
    pub flap: f32,
    pub flap_speed: f32,
    /// Enderman screaming state — raises the head.
    pub is_creepy: bool,
    /// Vanilla `isShaking` (zombie-family conversion, a cold strider):
    /// shakes the whole body.
    pub is_converting: bool,
    /// Vanilla `getMainHandItem()`'s kind.
    pub main_hand: Option<ItemKind>,
    /// Witch per-entity nose-wobble rate, resolved from the entity id.
    pub nose_wobble_speed: f32,
    /// Tamable sitting pose (wolf/cat).
    pub is_sitting: bool,
    /// Riding something: humanoids sit (`HumanoidRenderState.isPassenger`).
    pub is_passenger: bool,
    pub is_sprinting: bool,
    /// Wolf anger — angry face texture is picked upstream; this pins the tail.
    pub is_angry: bool,
    /// Wolf tail pitch (vanilla `getTailAngle`), radians.
    pub tail_angle: f32,
    /// Wolf beg head tilt, radians, interpolated.
    pub head_roll_angle: f32,
    /// Wolf wet-shake progress 0..2, interpolated.
    pub shake_anim: f32,
    /// Cat lie-down / relax springs, interpolated.
    pub lie_down_amount: f32,
    pub lie_down_amount_tail: f32,
    pub relax_state_one_amount: f32,
    /// Rabbit hop keyframe clock, seconds since the hop started.
    pub hop_elapsed_secs: Option<f32>,
    /// Equine grass-eat / rear-up / feeding springs, interpolated.
    pub eat_anim: f32,
    pub stand_anim: f32,
    pub feeding_anim: f32,
    /// Equine tail swish (client-local RNG counter).
    pub animate_tail: bool,
    /// Fish flop pose / squid body branch.
    pub is_in_water: bool,
    /// Squid tentacle stroke angle, interpolated.
    pub tentacle_angle: f32,
    /// Vanilla `SlimeRenderState.squish`, interpolated.
    pub squish: f32,
    /// Bat pose flag + its fly/rest animation clock.
    pub bat_resting: bool,
    pub bat_elapsed_secs: Option<f32>,
    /// Sniffer search flag + its five animation clocks.
    pub sniffer: entity_model::SnifferAnims,
    pub allay: entity_model::AllayAnims,
    pub copper_golem: entity_model::CopperGolemAnims,
    /// Llama carpet or trader decor.
    pub llama_decor: Option<LlamaDecor>,
    /// Vanilla `HappyGhastRenderer`'s `SimpleEquipmentLayer`: the body
    /// item's `happy_ghast_body` layers on the harness model.
    pub happy_ghast_harness: Option<ArmorRenderInfo>,
    pub happy_ghast: entity_model::HappyGhastAnims,
    /// Vanilla `StriderRenderer`'s `SimpleEquipmentLayer`: the saddle
    /// item's `strider_saddle` layers, adults only.
    pub saddle: Option<ArmorRenderInfo>,
    /// Vanilla `isVehicle`, `StriderRenderState.isRidden`.
    pub is_ridden: bool,
    pub bee: entity_model::BeeAnims,
    pub fox: entity_model::FoxAnims,
    /// Axolotl animator factors and baby animation clocks.
    pub axolotl: entity_model::AxolotlAnims,
    pub panda: entity_model::PandaAnims,
    pub armadillo: entity_model::ArmadilloAnims,
    pub goat: entity_model::GoatAnims,
    pub ender_dragon: entity_model::EnderDragonAnims,
    pub wither: entity_model::WitherAnims,
    pub parrot: entity_model::ParrotAnims,
    /// `DolphinRenderState.isMoving`.
    pub dolphin_moving: bool,
    pub turtle: entity_model::TurtleAnims,
    pub piglin: entity_model::PiglinAnims,
    pub illager: entity_model::IllagerAnims,
    pub ravager: entity_model::RavagerAnims,
    pub guardian: entity_model::GuardianAnims,
    pub creaking: entity_model::CreakingAnims,
    pub warden: entity_model::WardenAnims,
    pub breeze: entity_model::BreezeAnims,
    /// `ArrowRenderState.shake`: the landing quiver's remaining ticks.
    pub arrow_shake: f32,
    /// `EvokerFangsRenderState.biteProgress`.
    pub bite_progress: f32,
    /// `EndCrystalRenderState.showsBottom`.
    pub crystal_shows_bottom: bool,
    /// The end crystal beam it draws
    /// (`EnderDragonRenderer.submitCrystalBeams`): where it starts,
    /// relative to the entity, and the way to its far end.
    pub crystal_beam: Option<(glam::Vec3, glam::Vec3)>,
    pub armor_stand: entity_model::ArmorStandPose,
    /// Iron golem countdowns; the punch one is partial-tick adjusted. The
    /// hoglin's and zoglin's headbutt (`attackAnimationRemainingTicks`) is
    /// the whole-tick punch countdown.
    pub golem_attack_ticks: f32,
    pub golem_offer_flower_ticks: u32,
    /// Base-model tint (wolf wet-shade grayscale); white for everyone else.
    pub base_tint: [f32; 4],
    /// Extra scale applied after the entity rotation (slime size + squish),
    /// shared by base and overlay draws.
    pub body_transform: Option<glam::Mat4>,
    /// Where a GUI box puts the entity, in its pixel space
    /// ([`EntityRenderer::draw_in_gui`]): before everything else.
    pub gui_pose: Option<glam::Mat4>,
    /// Interpolated entity age in ticks; drives the undead idle arm bob.
    pub age_in_ticks: f32,
    /// Arm-swing progress 0..1; drives the zombie attack swing.
    pub attack_time: f32,
    /// A player's hands and body pose.
    pub avatar: AvatarPose,
    /// Skip frustum/distance culling: the 3rd-person self entity, which sits at
    /// the camera and must never blink out, and the dragon.
    pub skip_cull: bool,
    pub shadow: super::entity_shadow::ShadowCaster,
    /// The glowing outline's colour (vanilla `EntityRenderState.outlineColor`),
    /// when the entity draws one.
    pub outline_color: Option<u32>,
    pub visibility: Visibility,
    /// Vanilla `EntityRenderState.lightCoords`.
    pub light: LightLevels,
    /// `EntityRenderState.displayFireAnimation`: the box a burning entity's
    /// flames fit.
    pub flame: Option<crate::entity::dimensions::EntityDimensions>,
    pub pack_shadow: PackShadow,
}

/// Everything inert: mob-family animation inputs zeroed, no overlays, white
/// tint. Construction sites spell out only the fields that apply to them.
impl Default for EntityRenderInfo {
    fn default() -> Self {
        Self {
            position: Position::new(0.0, 0.0, 0.0),
            head_x_rot_deg: 0.0,
            head_y_rot_deg: 0.0,
            body_y_rot_deg: 0.0,
            is_sleeping: false,
            sleeping_direction: None,
            sleeping_eye_height: crate::player::STANDING_EYE_HEIGHT,
            is_baby: false,
            skin_parts: 0,
            is_crouching: false,
            fall_flying: None,
            elytra_rot: glam::Vec3::ZERO,
            walk_anim_pos: 0.0,
            walk_anim_speed: 0.0,
            entity_kind: EntityKind::Player,
            player_uuid: None,
            armor: Default::default(),
            held_items: Default::default(),
            left_handed: false,
            foil: false,
            layer_block: None,
            variant_index: 0,
            overlay_tints: [None; MAX_OVERLAYS],
            overlay_variants: [0; MAX_OVERLAYS],
            is_unhappy: false,
            head_y_offset: 0.0,
            head_x_rot_deg_override: None,
            has_red_overlay: false,
            white_overlay_progress: 0.0,
            rowing_time_left: 0.0,
            rowing_time_right: 0.0,
            death_time: 0.0,
            aggressive: false,
            flap: 0.0,
            flap_speed: 0.0,
            is_creepy: false,
            is_converting: false,
            main_hand: None,
            nose_wobble_speed: 0.0,
            is_sitting: false,
            is_passenger: false,
            is_sprinting: false,
            is_angry: false,
            tail_angle: 0.0,
            head_roll_angle: 0.0,
            shake_anim: 0.0,
            lie_down_amount: 0.0,
            lie_down_amount_tail: 0.0,
            relax_state_one_amount: 0.0,
            hop_elapsed_secs: None,
            eat_anim: 0.0,
            stand_anim: 0.0,
            feeding_anim: 0.0,
            animate_tail: false,
            is_in_water: false,
            tentacle_angle: 0.0,
            squish: 0.0,
            bat_resting: false,
            bat_elapsed_secs: None,
            sniffer: entity_model::SnifferAnims::default(),
            allay: entity_model::AllayAnims::default(),
            copper_golem: entity_model::CopperGolemAnims::default(),
            llama_decor: None,
            happy_ghast_harness: None,
            happy_ghast: entity_model::HappyGhastAnims::default(),
            saddle: None,
            is_ridden: false,
            bee: entity_model::BeeAnims::default(),
            fox: entity_model::FoxAnims::default(),
            axolotl: entity_model::AxolotlAnims::default(),
            panda: entity_model::PandaAnims::default(),
            armadillo: entity_model::ArmadilloAnims::default(),
            goat: entity_model::GoatAnims::default(),
            ender_dragon: entity_model::EnderDragonAnims::default(),
            wither: entity_model::WitherAnims::default(),
            parrot: entity_model::ParrotAnims::default(),
            dolphin_moving: false,
            turtle: entity_model::TurtleAnims::default(),
            piglin: entity_model::PiglinAnims::default(),
            illager: entity_model::IllagerAnims::default(),
            ravager: entity_model::RavagerAnims::default(),
            guardian: entity_model::GuardianAnims::default(),
            creaking: entity_model::CreakingAnims::default(),
            warden: entity_model::WardenAnims::default(),
            breeze: entity_model::BreezeAnims::default(),
            arrow_shake: 0.0,
            bite_progress: 0.0,
            crystal_shows_bottom: true,
            crystal_beam: None,
            armor_stand: Default::default(),
            golem_attack_ticks: 0.0,
            golem_offer_flower_ticks: 0,
            base_tint: WHITE_TINT,
            body_transform: None,
            gui_pose: None,
            age_in_ticks: 0.0,
            attack_time: 0.0,
            avatar: Default::default(),
            skip_cull: false,
            outline_color: None,
            visibility: Visibility::Visible,
            shadow: Default::default(),
            light: LightLevels::FULL_BRIGHT,
            flame: None,
            pack_shadow: PackShadow::Entity,
        }
    }
}

/// What an entity is to a shader pack's shadow pass (Iris's `ShadowRenderer`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum PackShadow {
    /// Cast with the pack's `shadowEntities`.
    #[default]
    Entity,
    /// The local player or its vehicle, cast with `shadowEntities` or
    /// `shadowPlayer`.
    Player,
    /// The local player in first person: a [`Self::Player`] the camera
    /// doesn't draw.
    FirstPersonPlayer,
    /// A spectator player, which casts none.
    Spectator,
}

/// Vanilla `isInvisible` with `isInvisibleToPlayer`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Visibility {
    #[default]
    Visible,
    /// Invisible, but the viewer sees through it: a spectator, or a teammate
    /// whose team sees friendly invisibles.
    Seen,
    /// Invisible to the viewer.
    Hidden,
}

/// Where [`EntityRenderer::draw`] draws: for the camera, into a shader
/// pack's shadow map, or in a GUI box.
#[derive(Clone, Copy, PartialEq)]
pub enum DrawTarget {
    Camera,
    Shadow(super::shaderpack::ShadowCasters),
    Gui,
}

/// Vanilla's `0x26` alpha on a `Seen` mob's body.
const SEEN_ALPHA: f32 = 38.0 / 255.0;

/// How an overlay layer is blended. Base/baby variants are always `Opaque`.
#[derive(Clone, Copy, PartialEq, Eq)]
enum OverlayKind {
    /// Cutout, depth-writing — sheep wool and all base models.
    Opaque,
    /// `Opaque` with backface culling (vanilla `entityCutoutCull`) — meshes
    /// with coplanar zero-depth quads (bat wings).
    OpaqueCulled,
    /// Translucent, depth-writing — the slime shell (vanilla
    /// `entityTranslucent`; the alpha lives in the texture).
    BodyTranslucent,
    /// Translucent, full-bright, depth-write off — spider glowing eyes.
    EyesTranslucent,
    /// Additive, full-bright, depth-writing, scrolling UV — charged creeper
    /// swirl.
    SwirlAdditive,
    /// Translucent, depth-writing, uncolored by the hurt flash, lit without
    /// per-face shading and never outlined, with a scrolling U: the breeze's
    /// wind and the wind charge (`RenderTypes.breezeWind`).
    BreezeWind,
    /// Depth only, no colour: a boat's water patch (`RenderTypes.waterMask`),
    /// which keeps water out of its hull.
    WaterMask,
}

struct MobVariant {
    texture_keys: &'static [ResourceId],
    fallback_size: u32,
    model: BakedEntityModel,
    vertex_buffer: rhi::backend::Buffer,
    texture: rhi::backend::Texture,
    texture_set: rhi::backend::BindGroup,
    overlay_kind: OverlayKind,
    /// A layer that leaves its outline while its mob is invisible and glows
    /// (vanilla `SheepWoolLayer`, `SlimeOuterLayer`).
    invisible_outline: bool,
    /// Overlay whose part poses (pivots/rotations/scales) differ from the
    /// base model's, so its part transforms can't be shared with the base
    /// (stray/bogged clothing: humanoid ±1.9 legs over skeleton ±2.0).
    own_pivots: bool,
}

struct MobEntry {
    adult_variants: Vec<MobVariant>,
    baby_variants: Option<Vec<MobVariant>>,
    /// Overlay slots, each with its own texture variants
    /// (`overlay_variants[slot]` picks one).
    adult_overlays: Vec<Vec<MobVariant>>,
    baby_overlays: Vec<Vec<MobVariant>>,
    anim: AnimationType,
}

struct PlayerSkinTexture {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
    slim: bool,
}

#[derive(Deserialize)]
struct EquipmentClientInfoJson {
    #[serde(default)]
    layers: HashMap<String, Vec<EquipmentLayerJson>>,
}

#[derive(Deserialize)]
struct EquipmentLayerJson {
    texture: String,
    #[serde(default)]
    dyeable: Option<EquipmentDyeableJson>,
}

#[derive(Deserialize)]
struct EquipmentDyeableJson {
    #[serde(default)]
    color_when_undyed: Option<i32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ArmorDye {
    None,
    Dyeable { color_when_undyed: Option<u32> },
}

struct ArmorLayerDef {
    texture_key: ResourceId,
    dye: ArmorDye,
}

#[derive(Default)]
struct ArmorAssetDef {
    humanoid: Vec<ArmorLayerDef>,
    leggings: Vec<ArmorLayerDef>,
    wings: Vec<ArmorLayerDef>,
    llama_body: Vec<ArmorLayerDef>,
    happy_ghast_body: Vec<ArmorLayerDef>,
    strider_saddle: Vec<ArmorLayerDef>,
}

struct ArmorTextureLayer {
    texture: rhi::backend::Texture,
    set: rhi::backend::BindGroup,
    dye: ArmorDye,
}

impl ArmorAsset {
    fn layers_for(&self, slot: usize) -> &[ArmorTextureLayer] {
        if slot == LEGS_SLOT {
            &self.leggings
        } else {
            &self.humanoid
        }
    }
}

fn armor_layer_tint(layer: &ArmorTextureLayer, armor: &ArmorRenderInfo) -> Option<[f32; 4]> {
    match layer.dye {
        ArmorDye::None => Some([1.0, 1.0, 1.0, 1.0]),
        ArmorDye::Dyeable { color_when_undyed } => {
            Some(rgb_tint(armor.dyed_color.or(color_when_undyed)?))
        }
    }
}

/// An opaque `0xRRGGBB` as an instance tint.
fn rgb_tint(rgb: u32) -> [f32; 4] {
    [
        ((rgb >> 16) & 0xff) as f32 / 255.0,
        ((rgb >> 8) & 0xff) as f32 / 255.0,
        (rgb & 0xff) as f32 / 255.0,
        1.0,
    ]
}

#[derive(Default)]
struct ArmorAsset {
    humanoid: Vec<ArmorTextureLayer>,
    leggings: Vec<ArmorTextureLayer>,
    wings: Vec<ArmorTextureLayer>,
    llama_body: Vec<ArmorTextureLayer>,
    happy_ghast_body: Vec<ArmorTextureLayer>,
    strider_saddle: Vec<ArmorTextureLayer>,
}

struct ArmorMesh {
    model: BakedEntityModel,
    vertex_buffer: rhi::backend::Buffer,
}

struct ArmorMeshes {
    humanoid: [ArmorMesh; 4],
    husk: [ArmorMesh; 4],
    wither_skeleton: [ArmorMesh; 4],
    zombie_villager: [ArmorMesh; 4],
    piglin: [ArmorMesh; 4],
    armor_stand: [ArmorMesh; 4],
    small_armor_stand: [ArmorMesh; 4],
    /// `LLAMA_DECOR` chestless and chested; the baby never shows a chest.
    llama_decor: [ArmorMesh; 2],
    baby_llama_decor: ArmorMesh,
    /// `HAPPY_GHAST_HARNESS` adult and baby.
    happy_ghast_harness: [ArmorMesh; 2],
    /// `STRIDER_SADDLE`.
    strider_saddle: ArmorMesh,
    /// `ELYTRA` and `ELYTRA_BABY`.
    elytra: [ArmorMesh; 2],
}

impl MobEntry {
    fn base_variant(&self, is_baby: bool, variant_index: u32) -> &MobVariant {
        let pool = if is_baby {
            self.baby_variants.as_ref().unwrap_or(&self.adult_variants)
        } else {
            &self.adult_variants
        };
        let idx = (variant_index as usize).min(pool.len().saturating_sub(1));
        &pool[idx]
    }

    fn overlays(&self, is_baby: bool) -> &[Vec<MobVariant>] {
        if is_baby {
            &self.baby_overlays
        } else {
            &self.adult_overlays
        }
    }

    fn overlay_variant(&self, is_baby: bool, slot: usize, variant_index: u32) -> &MobVariant {
        let pool = &self.overlays(is_baby)[slot];
        let idx = (variant_index as usize).min(pool.len().saturating_sub(1));
        &pool[idx]
    }
}

pub const WHITE_TINT: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

/// Before 26.2 the riptide's texture isn't in the trident's folder.
const SPIN_ATTACK_TEX: &[&[ResourceId]] = &[&[
    resource_id!("minecraft:textures/entity/trident/trident_riptide.png"),
    resource_id!("minecraft:textures/entity/trident_riptide.png"),
]];

/// Each mob's flattened variant pool by registry path; the net handler
/// resolves synced registry entries by name against these same slices (so
/// their order is pomme's, not the protocol id's), and the renderer
/// constructor asserts the pools line up.
pub const CHICKEN_VARIANT_ORDER: &[&str] = &["temperate", "warm", "cold"];
pub const COW_VARIANT_ORDER: &[&str] = &["temperate", "cold", "warm"];
/// Wolf pool interleaves 3 state textures (wild/tame/angry) per variant.
pub const WOLF_VARIANT_ORDER: &[&str] = &[
    "pale", "spotted", "snowy", "black", "ashen", "rusty", "woods", "chestnut", "striped",
];
pub const CAT_VARIANT_ORDER: &[&str] = &[
    "all_black",
    "black",
    "british_shorthair",
    "calico",
    "jellie",
    "persian",
    "ragdoll",
    "red",
    "siamese",
    "tabby",
    "white",
];

/// Pool length the `*_VARIANT_ORDER` slice implies for mobs whose variant
/// index comes from a synced registry.
fn expected_variant_count(kind: EntityKind) -> Option<usize> {
    match kind {
        EntityKind::Chicken => Some(CHICKEN_VARIANT_ORDER.len()),
        EntityKind::Cow => Some(COW_VARIANT_ORDER.len()),
        EntityKind::Wolf => Some(WOLF_VARIANT_ORDER.len() * 3),
        EntityKind::Cat => Some(CAT_VARIANT_ORDER.len()),
        _ => None,
    }
}

/// Vanilla `OverlayTexture` hurt pixel (ARGB 0xB2FF0000): rgb is the overlay
/// color, `a` is how much of the base color survives the mix.
const HURT_OVERLAY: [f32; 4] = [1.0, 0.0, 0.0, 178.0 / 255.0];
pub(crate) const NO_OVERLAY: [f32; 4] = [0.0, 0.0, 0.0, 1.0];
pub(super) const ENTITY_ALPHA_CUTOFF: f32 = 0.5;
pub(crate) const ARMOR_ALPHA_CUTOFF: f32 = 0.1;
/// `ENTITY_TRANSLUCENT` and `BREEZE_WIND`'s `ALPHA_CUTOUT`.
const TRANSLUCENT_ALPHA_CUTOFF: f32 = 0.1;

pub const WOOL_COLOR_RGBA: [[f32; 4]; 16] = [
    rgb(0xF0F0F0), // 0 white
    rgb(0xEB8844), // 1 orange
    rgb(0xC354CD), // 2 magenta
    rgb(0x6689D3), // 3 light_blue
    rgb(0xDECF2A), // 4 yellow
    rgb(0x41CD34), // 5 lime
    rgb(0xD88198), // 6 pink
    rgb(0x434343), // 7 gray
    rgb(0xABABAB), // 8 light_gray
    rgb(0x287697), // 9 cyan
    rgb(0x7B2FBE), // 10 purple
    rgb(0x253192), // 11 blue
    rgb(0x51301A), // 12 brown
    rgb(0x3B511A), // 13 green
    rgb(0xB3312C), // 14 red
    rgb(0x1E1B1B), // 15 black
];

const fn rgb(hex: u32) -> [f32; 4] {
    let r = ((hex >> 16) & 0xFF) as f32 / 255.0;
    let g = ((hex >> 8) & 0xFF) as f32 / 255.0;
    let b = (hex & 0xFF) as f32 / 255.0;
    [r, g, b, 1.0]
}

pub fn wool_color_tint(color: u8) -> [f32; 4] {
    WOOL_COLOR_RGBA[(color & 0x0F) as usize]
}

/// Vanilla `DyeColor.getTextureDiffuseColor` — the modern dye table used by
/// collar layers (`WOOL_COLOR_RGBA` above is the legacy wool table).
pub const DYE_COLOR_RGBA: [[f32; 4]; 16] = [
    rgb(0xF9FFFE), // 0 white
    rgb(0xF9801D), // 1 orange
    rgb(0xC74EBD), // 2 magenta
    rgb(0x3AB3DA), // 3 light_blue
    rgb(0xFED83D), // 4 yellow
    rgb(0x80C71F), // 5 lime
    rgb(0xF38BAA), // 6 pink
    rgb(0x474F52), // 7 gray
    rgb(0x9D9D97), // 8 light_gray
    rgb(0x169C9C), // 9 cyan
    rgb(0x8932B8), // 10 purple
    rgb(0x3C44AA), // 11 blue
    rgb(0x835432), // 12 brown
    rgb(0x5E7C16), // 13 green
    rgb(0xB02E26), // 14 red
    rgb(0x1D1D21), // 15 black
];

/// Out-of-range ids are white (vanilla `DyeColor.byId`).
pub fn dye_color_tint(color: u8) -> [f32; 4] {
    DYE_COLOR_RGBA
        .get(color as usize)
        .copied()
        .unwrap_or(DYE_COLOR_RGBA[0])
}

pub fn jeb_sheep_tint(entity_id: i32, age_in_ticks: u32) -> [f32; 4] {
    let base = (age_in_ticks / 25).wrapping_add(entity_id as u32);
    let c1 = (base % 16) as usize;
    let c2 = ((base + 1) % 16) as usize;
    let t = (age_in_ticks % 25) as f32 / 25.0;
    let a = WOOL_COLOR_RGBA[c1];
    let b = WOOL_COLOR_RGBA[c2];
    [
        a[0] * (1.0 - t) + b[0] * t,
        a[1] * (1.0 - t) + b[1] * t,
        a[2] * (1.0 - t) + b[2] * t,
        1.0,
    ]
}

fn equipment_texture_key(texture: &str, layer_type: &str) -> Option<ResourceId> {
    let (namespace, path) = texture.split_once(':').unwrap_or(("minecraft", texture));
    let path = format!("textures/entity/equipment/{layer_type}/{path}.png");
    ResourceId::from_parts(namespace, &path).ok()
}

fn discover_equipment_json(resources: &dyn ResourceManager) -> HashMap<String, ResourceContent> {
    let entries = match resources.list_resources("equipment", &|id| id.path().ends_with(".json")) {
        Ok(entries) => entries,
        Err(error) => {
            tracing::warn!("Failed to list equipment definitions: {error}");
            return HashMap::new();
        }
    };
    entries
        .into_iter()
        .filter_map(|(id, resource)| {
            let path = id
                .path()
                .strip_prefix("equipment/")?
                .strip_suffix(".json")?;
            Some((
                format!("{}:{path}", id.namespace()),
                resource.content().clone(),
            ))
        })
        .collect()
}

fn read_equipment_json(content: &ResourceContent) -> Option<EquipmentClientInfoJson> {
    serde_json::from_reader(content.open().ok()?)
        .map_err(|error| {
            tracing::warn!(
                "Failed to parse equipment definition {}: {error}",
                content.id()
            );
            error
        })
        .ok()
}

fn armor_layer_defs(layers: &[EquipmentLayerJson], layer_type: &str) -> Vec<ArmorLayerDef> {
    layers
        .iter()
        .filter_map(|layer| {
            let texture_key = equipment_texture_key(&layer.texture, layer_type)?;
            let dye = layer
                .dyeable
                .as_ref()
                .map_or(ArmorDye::None, |dyeable| ArmorDye::Dyeable {
                    color_when_undyed: dyeable
                        .color_when_undyed
                        .map(|color| color as u32 & 0x00ff_ffff),
                });
            Some(ArmorLayerDef { texture_key, dye })
        })
        .collect()
}

fn load_armor_asset_defs(resources: &dyn ResourceManager) -> HashMap<String, ArmorAssetDef> {
    discover_equipment_json(resources)
        .into_iter()
        .filter_map(|(id, path)| {
            let info = read_equipment_json(&path)?;
            let layers = |ty| {
                info.layers
                    .get(ty)
                    .map_or_else(Vec::new, |layers| armor_layer_defs(layers, ty))
            };
            let humanoid = layers("humanoid");
            let leggings = layers("humanoid_leggings");
            // TODO: `use_player_texture`, which draws the wearer's cape
            // instead; pomme has no capes yet.
            let wings = layers("wings");
            let llama_body = layers("llama_body");
            let happy_ghast_body = layers("happy_ghast_body");
            let strider_saddle = layers("strider_saddle");
            (!humanoid.is_empty()
                || !leggings.is_empty()
                || !wings.is_empty()
                || !llama_body.is_empty()
                || !happy_ghast_body.is_empty()
                || !strider_saddle.is_empty())
            .then_some((
                id,
                ArmorAssetDef {
                    humanoid,
                    leggings,
                    wings,
                    llama_body,
                    happy_ghast_body,
                    strider_saddle,
                },
            ))
        })
        .collect()
}

#[allow(clippy::too_many_arguments)]
fn build_armor_texture_layer(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    def: ArmorLayerDef,
) -> ArmorTextureLayer {
    let resource = resources.get_resource(&def.texture_key).ok().flatten();
    let (pixels, width, height) = resource
        .and_then(|r| util::load_resource_png(r.content()))
        .unwrap_or_else(|| {
            tracing::warn!(
                "Failed to load equipment texture {}, using fallback",
                def.texture_key
            );
            fallback_texture(64)
        });
    let texture = util::create_sampled_texture(device, "armor_texture", &pixels, width, height);

    let set = util::create_texture_group(device, texture_layout, texture.handle(), texture_sampler);

    ArmorTextureLayer {
        texture,
        set,
        dye: def.dye,
    }
}

/// Loads every equipment definition with humanoid or llama layers and
/// uploads its textures.
fn load_armor_assets(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
) -> HashMap<String, ArmorAsset> {
    let defs = load_armor_asset_defs(resources);
    defs.into_iter()
        .map(|(id, def)| {
            let build = |layer| {
                build_armor_texture_layer(device, texture_layout, texture_sampler, resources, layer)
            };
            (
                id,
                ArmorAsset {
                    humanoid: def.humanoid.into_iter().map(build).collect(),
                    leggings: def.leggings.into_iter().map(build).collect(),
                    wings: def.wings.into_iter().map(build).collect(),
                    llama_body: def.llama_body.into_iter().map(build).collect(),
                    happy_ghast_body: def.happy_ghast_body.into_iter().map(build).collect(),
                    strider_saddle: def.strider_saddle.into_iter().map(build).collect(),
                },
            )
        })
        .collect()
}

fn build_armor_mesh(device: &rhi::backend::Device, model: BakedEntityModel) -> ArmorMesh {
    let vertex_buffer = rhi::backend::Buffer::with_data(
        device,
        "armor_vertices",
        bytemuck::cast_slice(&model.vertices),
        rhi::BufferUsages::VERTEX,
    );
    ArmorMesh {
        model,
        vertex_buffer,
    }
}

fn build_armor_meshes(device: &rhi::backend::Device) -> ArmorMeshes {
    let bake = |bake_slot: fn(entity_model::HumanoidArmorSlot) -> BakedEntityModel| {
        entity_model::HumanoidArmorSlot::ALL.map(|slot| build_armor_mesh(device, bake_slot(slot)))
    };
    ArmorMeshes {
        humanoid: bake(entity_model::bake_humanoid_armor_model),
        husk: bake(entity_model::bake_husk_armor_model),
        wither_skeleton: bake(entity_model::bake_wither_skeleton_armor_model),
        zombie_villager: bake(entity_model::bake_zombie_villager_armor_model),
        piglin: bake(entity_model::bake_piglin_armor_model),
        armor_stand: bake(entity_model::bake_armor_stand_armor_model),
        small_armor_stand: bake(entity_model::bake_small_armor_stand_armor_model),
        llama_decor: [false, true]
            .map(|chest| build_armor_mesh(device, entity_model::bake_llama_decor_model(chest))),
        baby_llama_decor: build_armor_mesh(device, entity_model::bake_baby_llama_decor_model()),
        happy_ghast_harness: [false, true].map(|baby| {
            build_armor_mesh(device, entity_model::bake_happy_ghast_harness_model(baby))
        }),
        strider_saddle: build_armor_mesh(device, entity_model::bake_strider_model()),
        elytra: [false, true]
            .map(|baby| build_armor_mesh(device, entity_model::bake_elytra_model(baby))),
    }
}

fn destroy_armor_assets(device: &rhi::backend::Device, assets: &mut HashMap<String, ArmorAsset>) {
    for layer in assets.drain().flat_map(|(_, asset)| {
        asset
            .humanoid
            .into_iter()
            .chain(asset.leggings)
            .chain(asset.wings)
            .chain(asset.llama_body)
            .chain(asset.happy_ghast_body)
            .chain(asset.strider_saddle)
    }) {
        layer.texture.destroy(device);
        layer.set.destroy(device);
    }
}

impl ArmorMeshes {
    // TODO: the other vanilla `HumanoidArmorLayer` wearers once pomme renders
    // them: parched, giant.
    fn for_entity(&self, kind: EntityKind, is_baby: bool, slot: usize) -> Option<&ArmorMesh> {
        if slot >= 4 {
            return None;
        }
        match kind {
            EntityKind::ArmorStand if is_baby => Some(&self.small_armor_stand[slot]),
            EntityKind::ArmorStand => Some(&self.armor_stand[slot]),
            // TODO: baby armor: the `HUMANOID_BABY` equipment layer type and
            // `HumanoidModel.createBabyArmorMeshSet`. The baby zombies' sets
            // need anisotropic `CubeDeformation`, which pomme's model format
            // lacks; the baby piglins' (`AbstractPiglinModel`, a uniform 0.7)
            // don't.
            _ if is_baby => None,
            EntityKind::ZombieVillager => Some(&self.zombie_villager[slot]),
            EntityKind::Husk => Some(&self.husk[slot]),
            EntityKind::WitherSkeleton => Some(&self.wither_skeleton[slot]),
            EntityKind::Piglin | EntityKind::PiglinBrute | EntityKind::ZombifiedPiglin => {
                Some(&self.piglin[slot])
            }
            EntityKind::Player
            | EntityKind::Zombie
            | EntityKind::Drowned
            | EntityKind::Skeleton
            | EntityKind::Stray
            | EntityKind::Bogged => Some(&self.humanoid[slot]),
            _ => None,
        }
    }
}

pub struct EntityRenderer {
    pipeline: rhi::backend::RenderPipeline,
    /// Opaque with backface culling — bat wings.
    culled_pipeline: rhi::backend::RenderPipeline,
    translucent_culled_pipeline: rhi::backend::RenderPipeline,
    /// Translucent, depth-writing — slime shell.
    body_translucent_pipeline: rhi::backend::RenderPipeline,
    /// Translucent, depth-write off — spider eyes.
    eyes_pipeline: rhi::backend::RenderPipeline,
    /// Additive, depth-writing — charged-creeper energy swirl.
    swirl_pipeline: rhi::backend::RenderPipeline,
    /// Depth only — boat water patches.
    water_mask_pipeline: rhi::backend::RenderPipeline,
    /// This frame's water patches, drawn just before translucent terrain.
    water_mask_records: Vec<DrawRecord>,
    /// Glowing outlines into the outline target, unculled then culled.
    outline_pipelines: [rhi::backend::RenderPipeline; 2],
    /// This frame's outline draws, paired with `outline_pipelines`.
    outline_records: [Vec<DrawRecord>; 2],
    /// This frame's [`PackLayer`] draws, kept for their own pack passes.
    pack_layers: [Vec<DrawRecord>; PackLayer::ALL.len()],
    /// The instances this frame's buffer holds.
    instance_count: usize,
    pipeline_layout: rhi::backend::PipelineLayout,
    camera_layout: rhi::backend::BindGroupLayout,
    texture_layout: rhi::backend::BindGroupLayout,
    camera_sets: Vec<rhi::backend::BindGroup>,
    camera_buffers: Vec<rhi::backend::Buffer>,
    /// The shared [`Lightmap`]'s group, set 2.
    lightmap_set: rhi::backend::BindGroup,
    /// The shader pack program being drawn through: `gbuffers_entities`
    /// in `draw`, which keeps the [`PackLayer`]s for their own programs, or
    /// a shadow one, which draws every layer. The texture binds at set 3.
    pub pack_binding: Option<super::shaderpack::PackBinding>,
    /// Per-instance vertex buffer (bound at binding 1), one per frame in
    /// flight.
    instance_buffers: Vec<rhi::backend::Buffer>,
    /// The same for a shader pack's shadow pass, which draws first.
    shadow_instance_buffers: Vec<rhi::backend::Buffer>,
    /// The camera and instances for an entity drawn in a GUI box
    /// ([`Self::draw_in_gui`]).
    gui_camera_sets: Vec<rhi::backend::BindGroup>,
    gui_camera_buffers: Vec<rhi::backend::Buffer>,
    gui_instance_buffers: Vec<rhi::backend::Buffer>,
    texture_sampler: rhi::backend::Sampler,
    /// REPEAT-wrap sampler for the scrolling swirl overlay.
    texture_sampler_repeat: rhi::backend::Sampler,
    mobs: HashMap<EntityKind, MobEntry>,
    armor_assets: HashMap<String, ArmorAsset>,
    armor_meshes: ArmorMeshes,
    /// Vanilla `SpinAttackEffectLayer`, around a riptiding player.
    spin_attack: MobVariant,
    player_skins: HashMap<uuid::Uuid, PlayerSkinTexture>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum BlendMode {
    Opaque,
    /// Opaque with backface culling (vanilla `entityCutoutCull`) — used by
    /// meshes with coplanar zero-depth quads (bat wings).
    OpaqueCulled,
    Translucent,
    /// Same blend as `Translucent` but keeps depth writes (vanilla
    /// `entityTranslucent` vs `EYES`).
    TranslucentDepthWrite,
    /// `TranslucentDepthWrite` with backface culling (vanilla
    /// `entityTranslucentCull`): an invisible mob the viewer sees through.
    TranslucentCulled,
    Additive,
    /// Depth writes only (`RenderTypes.waterMask`).
    WaterMask,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum AnimationType {
    Quadruped,
    Chicken,
    Humanoid,
    Enderman,
    Zombie,
    Skeleton,
    Spider,
    Silverfish,
    Endermite,
    Tadpole,
    Vex,
    EndCrystal,
    Villager,
    Illager,
    Phantom,
    Guardian,
    Creaking,
    Warden,
    Breeze,
    WindCharge,
    Witch,
    Wolf,
    /// Cat and ocelot (ocelots only drive the crouch/sprint inputs).
    Feline,
    Rabbit,
    /// Horse family; the hook set is derived from (entity kind, is_baby).
    Equine,
    Squid,
    Bat,
    Sniffer,
    Allay,
    SnowGolem,
    CopperGolem,
    Axolotl,
    PolarBear,
    Fox,
    Panda,
    Armadillo,
    Goat,
    /// Hoglin and zoglin.
    Hoglin,
    Ravager,
    EnderDragon,
    Wither,
    /// Ghast and happy ghast tentacles, plus the happy ghast's harness poses.
    Ghast,
    /// Blaze rod rings and head look.
    Blaze,
    Strider,
    /// Piglin and brute (`PiglinModel`), or the zombified piglin
    /// (`ZombifiedPiglinModel`).
    Piglin,
    Bee,
    Parrot,
    Dolphin,
    Turtle,
    /// Cod, salmon, tropical fish, pufferfish.
    Fish,
    Golem,
    /// Paddles (`AbstractBoatModel.setupAnim`).
    Boat,
    /// The landing quiver (`ArrowModel.setupAnim`).
    Arrow,
    /// The jaws, rise and shrink (`EvokerFangsModel.setupAnim`).
    EvokerFangs,
    /// The synced poses (`ArmorStandModel.setupAnim`).
    ArmorStand,
    /// Slices spread by the squish (`MagmaCubeModel.setupAnim`).
    MagmaCube,
    /// No part animation (slime — size/squish live in the body transform).
    Static,
}

struct VariantDef {
    model: BakedEntityModel,
    /// Outer slice: one entry per texture variant (variant_index). Inner slice:
    /// fallback chain of resource IDs.
    tex_variants: &'static [&'static [ResourceId]],
    tex_size: u32,
    overlay_kind: OverlayKind,
    invisible_outline: bool,
}

struct MobDef {
    kind: EntityKind,
    anim: AnimationType,
    adult: Vec<VariantDef>,
    baby: Option<VariantDef>,
    adult_overlays: Vec<VariantDef>,
    baby_overlays: Vec<VariantDef>,
}

fn mob_definitions() -> Vec<MobDef> {
    // One single-fallback texture entry per name under an entity texture dir.
    macro_rules! tex_table {
        ($dir:expr => $($name:literal),+ $(,)?) => {
            &[$(&[resource_id!(concat!("minecraft:textures/entity/", $dir, "/", $name, ".png"))]),+]
        };
    }
    // The villager and zombie-villager overlay dirs ship identical
    // registry-ordered file names; each list is written once here and both
    // mobs' tables expand from it. Types index by the builtin VillagerKind
    // registry order, professions by VillagerProfession order minus "none"
    // (which has no texture), levels by profession level 1-5 minus one.
    macro_rules! villager_type_table {
        ($dir:expr) => {
            tex_table!($dir => "desert", "jungle", "plains", "savanna", "snow", "swamp", "taiga")
        };
    }
    macro_rules! villager_profession_table {
        ($dir:expr) => {
            tex_table!($dir => "armorer", "butcher", "cartographer", "cleric", "farmer",
                "fisherman", "fletcher", "leatherworker", "librarian", "mason", "nitwit",
                "shepherd", "toolsmith", "weaponsmith")
        };
    }
    macro_rules! villager_level_table {
        ($dir:expr) => {
            tex_table!($dir => "stone", "iron", "gold", "emerald", "diamond")
        };
    }

    const PIG_ADULT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/pig/pig_temperate.png"),
        resource_id!("minecraft:textures/entity/pig/temperate_pig.png"),
    ]];
    const PIG_BABY_TEX: &[&[ResourceId]] = &[&[resource_id!(
        "minecraft:textures/entity/pig/pig_temperate_baby.png"
    )]];
    const COW_ADULT_TEX: &[&[ResourceId]] = &[
        &[
            resource_id!("minecraft:textures/entity/cow/cow_temperate.png"),
            resource_id!("minecraft:textures/entity/cow/cow.png"),
        ],
        &[resource_id!("minecraft:textures/entity/cow/cow_cold.png")],
        &[resource_id!("minecraft:textures/entity/cow/cow_warm.png")],
    ];
    const COW_BABY_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_temperate_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_cold_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/cow/cow_warm_baby.png"
        )],
    ];
    // The two normal-mesh variants share one VariantDef, the cold mesh gets
    // its own; the flattened pool follows CHICKEN_VARIANT_ORDER.
    const CHICKEN_NORMAL_TEX: &[&[ResourceId]] = &[
        &[
            resource_id!("minecraft:textures/entity/chicken/chicken_temperate.png"),
            resource_id!("minecraft:textures/entity/chicken.png"),
        ],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_warm.png"
        )],
    ];
    const CHICKEN_COLD_TEX: &[&[ResourceId]] = &[&[resource_id!(
        "minecraft:textures/entity/chicken/chicken_cold.png"
    )]];
    const CHICKEN_BABY_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_temperate_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_warm_baby.png"
        )],
        &[resource_id!(
            "minecraft:textures/entity/chicken/chicken_cold_baby.png"
        )],
    ];
    const SHEEP_ADULT_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep");
    const SHEEP_BABY_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_baby");
    const SHEEP_WOOL_UNDERCOAT_TEX: &[&[ResourceId]] =
        tex_table!("sheep" => "sheep_wool_undercoat");
    const SHEEP_WOOL_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_wool");
    const SHEEP_BABY_WOOL_TEX: &[&[ResourceId]] = tex_table!("sheep" => "sheep_wool_baby");
    const ZOMBIE_TEX: &[&[ResourceId]] = tex_table!("zombie" => "zombie");
    const ZOMBIE_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "zombie_baby");
    const HUSK_TEX: &[&[ResourceId]] = tex_table!("zombie" => "husk");
    const HUSK_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "husk_baby");
    const DROWNED_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned");
    const DROWNED_BABY_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned_baby");
    const DROWNED_OUTER_TEX: &[&[ResourceId]] = tex_table!("zombie" => "drowned_outer_layer");
    const DROWNED_OUTER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("zombie" => "drowned_outer_layer_baby");
    const ZOMBIE_VILLAGER_TEX: &[&[ResourceId]] =
        tex_table!("zombie_villager" => "zombie_villager");
    const ZOMBIE_VILLAGER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("zombie_villager" => "zombie_villager_baby");
    const ZOMBIE_VILLAGER_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("zombie_villager/type");
    const ZOMBIE_VILLAGER_BABY_TYPE_TEX: &[&[ResourceId]] =
        villager_type_table!("zombie_villager/baby");
    const ZOMBIE_VILLAGER_PROFESSION_TEX: &[&[ResourceId]] =
        villager_profession_table!("zombie_villager/profession");
    const ZOMBIE_VILLAGER_LEVEL_TEX: &[&[ResourceId]] =
        villager_level_table!("zombie_villager/profession_level");
    // Wolf pool: variant_index = variant * 3 + state (0 wild, 1 tame,
    // 2 angry); variants follow WOLF_VARIANT_ORDER.
    const WOLF_TEX: &[&[ResourceId]] = tex_table!("wolf" =>
        "wolf", "wolf_tame", "wolf_angry",
        "wolf_spotted", "wolf_spotted_tame", "wolf_spotted_angry",
        "wolf_snowy", "wolf_snowy_tame", "wolf_snowy_angry",
        "wolf_black", "wolf_black_tame", "wolf_black_angry",
        "wolf_ashen", "wolf_ashen_tame", "wolf_ashen_angry",
        "wolf_rusty", "wolf_rusty_tame", "wolf_rusty_angry",
        "wolf_woods", "wolf_woods_tame", "wolf_woods_angry",
        "wolf_chestnut", "wolf_chestnut_tame", "wolf_chestnut_angry",
        "wolf_striped", "wolf_striped_tame", "wolf_striped_angry");
    const WOLF_BABY_TEX: &[&[ResourceId]] = tex_table!("wolf" =>
        "wolf_baby", "wolf_tame_baby", "wolf_angry_baby",
        "wolf_spotted_baby", "wolf_spotted_tame_baby", "wolf_spotted_angry_baby",
        "wolf_snowy_baby", "wolf_snowy_tame_baby", "wolf_snowy_angry_baby",
        "wolf_black_baby", "wolf_black_tame_baby", "wolf_black_angry_baby",
        "wolf_ashen_baby", "wolf_ashen_tame_baby", "wolf_ashen_angry_baby",
        "wolf_rusty_baby", "wolf_rusty_tame_baby", "wolf_rusty_angry_baby",
        "wolf_woods_baby", "wolf_woods_tame_baby", "wolf_woods_angry_baby",
        "wolf_chestnut_baby", "wolf_chestnut_tame_baby", "wolf_chestnut_angry_baby",
        "wolf_striped_baby", "wolf_striped_tame_baby", "wolf_striped_angry_baby");
    const WOLF_COLLAR_TEX: &[&[ResourceId]] = tex_table!("wolf" => "wolf_collar");
    const WOLF_COLLAR_BABY_TEX: &[&[ResourceId]] = tex_table!("wolf" => "wolf_collar_baby");
    // Cat pool follows CAT_VARIANT_ORDER.
    const CAT_TEX: &[&[ResourceId]] = tex_table!("cat" =>
        "cat_all_black", "cat_black", "cat_british_shorthair", "cat_calico", "cat_jellie",
        "cat_persian", "cat_ragdoll", "cat_red", "cat_siamese", "cat_tabby", "cat_white");
    const CAT_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" =>
        "cat_all_black_baby", "cat_black_baby", "cat_british_shorthair_baby", "cat_calico_baby",
        "cat_jellie_baby", "cat_persian_baby", "cat_ragdoll_baby", "cat_red_baby",
        "cat_siamese_baby", "cat_tabby_baby", "cat_white_baby");
    const CAT_COLLAR_TEX: &[&[ResourceId]] = tex_table!("cat" => "cat_collar");
    const CAT_COLLAR_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" => "cat_collar_baby");
    const OCELOT_TEX: &[&[ResourceId]] = tex_table!("cat" => "ocelot");
    const OCELOT_BABY_TEX: &[&[ResourceId]] = tex_table!("cat" => "ocelot_baby");
    // Rabbit: variant ids 0-6 in vanilla id order, slot 7 = the "Toast"
    // custom-name override.
    const RABBIT_TEX: &[&[ResourceId]] = tex_table!("rabbit" =>
        "rabbit_brown", "rabbit_white", "rabbit_black", "rabbit_white_splotched",
        "rabbit_gold", "rabbit_salt", "rabbit_caerbannog", "rabbit_toast");
    const RABBIT_BABY_TEX: &[&[ResourceId]] = tex_table!("rabbit" =>
        "rabbit_brown_baby", "rabbit_white_baby", "rabbit_black_baby",
        "rabbit_white_splotched_baby", "rabbit_gold_baby", "rabbit_salt_baby",
        "rabbit_caerbannog_baby", "rabbit_toast_baby");
    // Horse variant_index = color id 0-6; markings overlay variant = id - 1.
    const HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_white", "horse_creamy", "horse_chestnut", "horse_brown", "horse_black",
        "horse_gray", "horse_darkbrown");
    const HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_white_baby", "horse_creamy_baby", "horse_chestnut_baby", "horse_brown_baby",
        "horse_black_baby", "horse_gray_baby", "horse_darkbrown_baby");
    const HORSE_MARKINGS_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_markings_white", "horse_markings_whitefield", "horse_markings_whitedots",
        "horse_markings_blackdots");
    const HORSE_MARKINGS_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" =>
        "horse_markings_white_baby", "horse_markings_whitefield_baby",
        "horse_markings_whitedots_baby", "horse_markings_blackdots_baby");
    const DONKEY_TEX: &[&[ResourceId]] = tex_table!("horse" => "donkey");
    const DONKEY_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "donkey_baby");
    const MULE_TEX: &[&[ResourceId]] = tex_table!("horse" => "mule");
    const MULE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "mule_baby");
    // `BoatRenderer` and `RaftRenderer` for each wood, with their chest
    // forms.
    #[rustfmt::skip]
    const BOATS: [(EntityKind, &[&[ResourceId]]); 22] = [
        (EntityKind::OakBoat, tex_table!("boat" => "oak")),
        (EntityKind::SpruceBoat, tex_table!("boat" => "spruce")),
        (EntityKind::BirchBoat, tex_table!("boat" => "birch")),
        (EntityKind::JungleBoat, tex_table!("boat" => "jungle")),
        (EntityKind::AcaciaBoat, tex_table!("boat" => "acacia")),
        (EntityKind::CherryBoat, tex_table!("boat" => "cherry")),
        (EntityKind::DarkOakBoat, tex_table!("boat" => "dark_oak")),
        (EntityKind::MangroveBoat, tex_table!("boat" => "mangrove")),
        (EntityKind::PaleOakBoat, tex_table!("boat" => "pale_oak")),
        (EntityKind::PoplarBoat, tex_table!("boat" => "poplar")),
        (EntityKind::BambooRaft, tex_table!("boat" => "bamboo")),
        (EntityKind::OakChestBoat, tex_table!("chest_boat" => "oak")),
        (EntityKind::SpruceChestBoat, tex_table!("chest_boat" => "spruce")),
        (EntityKind::BirchChestBoat, tex_table!("chest_boat" => "birch")),
        (EntityKind::JungleChestBoat, tex_table!("chest_boat" => "jungle")),
        (EntityKind::AcaciaChestBoat, tex_table!("chest_boat" => "acacia")),
        (EntityKind::CherryChestBoat, tex_table!("chest_boat" => "cherry")),
        (EntityKind::DarkOakChestBoat, tex_table!("chest_boat" => "dark_oak")),
        (EntityKind::MangroveChestBoat, tex_table!("chest_boat" => "mangrove")),
        (EntityKind::PaleOakChestBoat, tex_table!("chest_boat" => "pale_oak")),
        (EntityKind::PoplarChestBoat, tex_table!("chest_boat" => "poplar")),
        (EntityKind::BambooChestRaft, tex_table!("chest_boat" => "bamboo")),
    ];
    const SKELETON_HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_skeleton");
    const SKELETON_HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_skeleton_baby");
    const ZOMBIE_HORSE_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_zombie");
    const ZOMBIE_HORSE_BABY_TEX: &[&[ResourceId]] = tex_table!("horse" => "horse_zombie_baby");
    const SQUID_TEX: &[&[ResourceId]] = tex_table!("squid" => "squid");
    const SQUID_BABY_TEX: &[&[ResourceId]] = tex_table!("squid" => "squid_baby");
    const GLOW_SQUID_TEX: &[&[ResourceId]] = tex_table!("squid" => "glow_squid");
    const GLOW_SQUID_BABY_TEX: &[&[ResourceId]] = tex_table!("squid" => "glow_squid_baby");
    const BAT_TEX: &[&[ResourceId]] = tex_table!("bat" => "bat");
    const SNIFFER_TEX: &[&[ResourceId]] = tex_table!("sniffer" => "sniffer");
    const SNIFFLET_TEX: &[&[ResourceId]] = tex_table!("sniffer" => "snifflet");
    const ALLAY_TEX: &[&[ResourceId]] = tex_table!("allay" => "allay");
    const SNOW_GOLEM_TEX: &[&[ResourceId]] = tex_table!("snow_golem" => "snow_golem");
    const WANDERING_TRADER_TEX: &[&[ResourceId]] =
        tex_table!("wandering_trader" => "wandering_trader");
    // Indexed by `WeatheringCopper.WeatherState`.
    const COPPER_GOLEM_TEX: &[&[ResourceId]] = tex_table!("copper_golem" =>
        "copper_golem", "copper_golem_exposed", "copper_golem_weathered", "copper_golem_oxidized");
    const COPPER_GOLEM_EYES_TEX: &[&[ResourceId]] = tex_table!("copper_golem" =>
        "copper_golem_eyes", "copper_golem_eyes_exposed", "copper_golem_eyes_weathered",
        "copper_golem_eyes_oxidized");
    const SULFUR_CUBE_OUTER_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_outer");
    const SULFUR_CUBE_OUTER_SMALL_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_outer_small");
    const SULFUR_CUBE_INNER_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_inner");
    const SULFUR_CUBE_INNER_SMALL_TEX: &[&[ResourceId]] =
        tex_table!("sulfur_cube" => "sulfur_cube_inner_small");
    const DOLPHIN_TEX: &[&[ResourceId]] = tex_table!("dolphin" => "dolphin");
    // Indexed by `Axolotl.Variant` id.
    const AXOLOTL_TEX: &[&[ResourceId]] = tex_table!("axolotl" =>
        "axolotl_lucy", "axolotl_wild", "axolotl_gold", "axolotl_cyan", "axolotl_blue");
    const AXOLOTL_BABY_TEX: &[&[ResourceId]] = tex_table!("axolotl" =>
        "axolotl_lucy_baby", "axolotl_wild_baby", "axolotl_gold_baby", "axolotl_cyan_baby",
        "axolotl_blue_baby");
    const POLAR_BEAR_TEX: &[&[ResourceId]] = tex_table!("bear" => "polarbear");
    const POLAR_BEAR_BABY_TEX: &[&[ResourceId]] = tex_table!("bear" => "polarbear_baby");
    // Indexed by `variant * 2 + sleeping`.
    const FOX_TEX: &[&[ResourceId]] =
        tex_table!("fox" => "fox", "fox_sleep", "fox_snow", "fox_snow_sleep");
    const FOX_BABY_TEX: &[&[ResourceId]] = tex_table!("fox" =>
        "fox_baby", "fox_sleep_baby", "fox_snow_baby", "fox_snow_sleep_baby");
    // Indexed by `Panda.Gene` id.
    const PANDA_TEX: &[&[ResourceId]] = tex_table!("panda" =>
        "panda", "panda_lazy", "panda_worried", "panda_playful", "panda_brown",
        "panda_weak", "panda_aggressive");
    const PANDA_BABY_TEX: &[&[ResourceId]] = tex_table!("panda" =>
        "panda_baby", "lazy_panda_baby", "worried_panda_baby", "playful_panda_baby",
        "brown_panda_baby", "weak_panda_baby", "aggressive_panda_baby");
    // Indexed by `angry * 2 + nectar`.
    const BEE_TEX: &[&[ResourceId]] =
        tex_table!("bee" => "bee", "bee_nectar", "bee_angry", "bee_angry_nectar");
    const BEE_BABY_TEX: &[&[ResourceId]] = tex_table!("bee" =>
        "bee_baby", "bee_nectar_baby", "bee_angry_baby", "bee_angry_nectar_baby");
    // Indexed by `Parrot.Variant` id.
    const PARROT_TEX: &[&[ResourceId]] = tex_table!("parrot" =>
        "parrot_red_blue", "parrot_blue", "parrot_green", "parrot_yellow_blue", "parrot_grey");
    const DOLPHIN_BABY_TEX: &[&[ResourceId]] = tex_table!("dolphin" => "dolphin_baby");
    const TURTLE_TEX: &[&[ResourceId]] = tex_table!("turtle" => "turtle");
    const TURTLE_BABY_TEX: &[&[ResourceId]] = tex_table!("turtle" => "turtle_baby");
    const ARMADILLO_TEX: &[&[ResourceId]] = tex_table!("armadillo" => "armadillo");
    const ARMADILLO_BABY_TEX: &[&[ResourceId]] = tex_table!("armadillo" => "armadillo_baby");
    const GOAT_TEX: &[&[ResourceId]] = tex_table!("goat" => "goat");
    const GOAT_BABY_TEX: &[&[ResourceId]] = tex_table!("goat" => "goat_baby");
    const HOGLIN_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "hoglin");
    const HOGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "hoglin_baby");
    const ZOGLIN_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "zoglin");
    const ZOGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("hoglin" => "zoglin_baby");
    const PIGLIN_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin");
    const PIGLIN_BABY_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin_baby");
    const PIGLIN_BRUTE_TEX: &[&[ResourceId]] = tex_table!("piglin" => "piglin_brute");
    const ZOMBIFIED_PIGLIN_TEX: &[&[ResourceId]] = tex_table!("piglin" => "zombified_piglin");
    const ZOMBIFIED_PIGLIN_BABY_TEX: &[&[ResourceId]] =
        tex_table!("piglin" => "zombified_piglin_baby");
    // Indexed by `GhastRenderState.isCharging`.
    const GHAST_TEX: &[&[ResourceId]] = tex_table!("ghast" => "ghast", "ghast_shooting");
    const BLAZE_TEX: &[&[ResourceId]] = tex_table!("blaze" => "blaze");
    const HAPPY_GHAST_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast");
    const HAPPY_GHAST_BABY_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast_baby");
    const HAPPY_GHAST_ROPES_TEX: &[&[ResourceId]] = tex_table!("ghast" => "happy_ghast_ropes");
    // Indexed by `StriderRenderState.isSuffocating`.
    const STRIDER_TEX: &[&[ResourceId]] = tex_table!("strider" => "strider", "strider_cold");
    const STRIDER_BABY_TEX: &[&[ResourceId]] =
        tex_table!("strider" => "strider_baby", "strider_cold_baby");
    // Indexed by `Llama.Variant` id.
    const LLAMA_TEX: &[&[ResourceId]] =
        tex_table!("llama" => "llama_creamy", "llama_white", "llama_brown", "llama_gray");
    const LLAMA_BABY_TEX: &[&[ResourceId]] = tex_table!("llama" =>
        "llama_creamy_baby", "llama_white_baby", "llama_brown_baby", "llama_gray_baby");
    // Indexed by `MushroomCow.Variant` id.
    const MOOSHROOM_TEX: &[&[ResourceId]] = tex_table!("cow" => "mooshroom_red", "mooshroom_brown");
    const MOOSHROOM_BABY_TEX: &[&[ResourceId]] =
        tex_table!("cow" => "mooshroom_red_baby", "mooshroom_brown_baby");
    const COD_TEX: &[&[ResourceId]] = tex_table!("fish" => "cod");
    const SALMON_TEX: &[&[ResourceId]] = tex_table!("fish" => "salmon");
    const PUFFERFISH_TEX: &[&[ResourceId]] = tex_table!("fish" => "pufferfish");
    const IRON_GOLEM_TEX: &[&[ResourceId]] = tex_table!("iron_golem" => "iron_golem");
    // Indexed by crackiness level minus one (low, medium, high).
    const IRON_GOLEM_CRACKINESS_TEX: &[&[ResourceId]] = tex_table!("iron_golem" =>
        "iron_golem_crackiness_low", "iron_golem_crackiness_medium",
        "iron_golem_crackiness_high");
    const TROPICAL_A_TEX: &[&[ResourceId]] = tex_table!("fish" => "tropical_a");
    const TROPICAL_B_TEX: &[&[ResourceId]] = tex_table!("fish" => "tropical_b");
    const TROPICAL_A_PATTERN_TEX: &[&[ResourceId]] = tex_table!("fish" =>
        "tropical_a_pattern_1", "tropical_a_pattern_2", "tropical_a_pattern_3",
        "tropical_a_pattern_4", "tropical_a_pattern_5", "tropical_a_pattern_6");
    const TROPICAL_B_PATTERN_TEX: &[&[ResourceId]] = tex_table!("fish" =>
        "tropical_b_pattern_1", "tropical_b_pattern_2", "tropical_b_pattern_3",
        "tropical_b_pattern_4", "tropical_b_pattern_5", "tropical_b_pattern_6");
    const SKELETON_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "skeleton");
    const STRAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "stray");
    const WITHER_SKELETON_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "wither_skeleton");
    const STRAY_OVERLAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "stray_overlay");
    const BOGGED_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "bogged");
    const BOGGED_OVERLAY_TEX: &[&[ResourceId]] = tex_table!("skeleton" => "bogged_overlay");
    const CREEPER_TEX: &[&[ResourceId]] = tex_table!("creeper" => "creeper");
    const CREEPER_ARMOR_TEX: &[&[ResourceId]] = tex_table!("creeper" => "creeper_armor");
    // Indexed by whether the invulnerable texture shows.
    const WITHER_TEX: &[&[ResourceId]] = tex_table!("wither" => "wither", "wither_invulnerable");
    const WITHER_ARMOR_TEX: &[&[ResourceId]] = tex_table!("wither" => "wither_armor");
    const SPIDER_TEX: &[&[ResourceId]] = tex_table!("spider" => "spider");
    const SPIDER_EYES_TEX: &[&[ResourceId]] = tex_table!("spider" => "spider_eyes");
    const CAVE_SPIDER_TEX: &[&[ResourceId]] = tex_table!("spider" => "cave_spider");
    const SILVERFISH_TEX: &[&[ResourceId]] = tex_table!("silverfish" => "silverfish");
    const RAVAGER_TEX: &[&[ResourceId]] = tex_table!("illager" => "ravager");
    const ENDERMITE_TEX: &[&[ResourceId]] = tex_table!("endermite" => "endermite");
    const TADPOLE_TEX: &[&[ResourceId]] = tex_table!("tadpole" => "tadpole");
    // Indexed by `VexRenderState.isCharging`.
    const VEX_TEX: &[&[ResourceId]] = tex_table!("illager" => "vex", "vex_charging");
    const DRAGON_TEX: &[&[ResourceId]] = tex_table!("enderdragon" => "dragon");
    const DRAGON_EYES_TEX: &[&[ResourceId]] = tex_table!("enderdragon" => "dragon_eyes");
    const ENDERMAN_TEX: &[&[ResourceId]] = tex_table!("enderman" => "enderman");
    const ENDERMAN_EYES_TEX: &[&[ResourceId]] = tex_table!("enderman" => "enderman_eyes");
    const SLIME_TEX: &[&[ResourceId]] = tex_table!("slime" => "slime");
    const MAGMA_CUBE_TEX: &[&[ResourceId]] = tex_table!("slime" => "magmacube");
    const WITCH_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/witch/witch.png"),
        resource_id!("minecraft:textures/entity/witch.png"),
    ]];
    const VILLAGER_TEX: &[&[ResourceId]] = tex_table!("villager" => "villager");
    const VILLAGER_BABY_TEX: &[&[ResourceId]] = tex_table!("villager" => "villager_baby");
    const VILLAGER_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("villager/type");
    const VILLAGER_BABY_TYPE_TEX: &[&[ResourceId]] = villager_type_table!("villager/baby");
    const VILLAGER_PROFESSION_TEX: &[&[ResourceId]] =
        villager_profession_table!("villager/profession");
    const VILLAGER_LEVEL_TEX: &[&[ResourceId]] = villager_level_table!("villager/profession_level");

    // Base and baby models, plus opaque overlays (sheep wool), are all Opaque.
    fn opaque(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            model,
            tex_variants,
            tex_size,
            overlay_kind: OverlayKind::Opaque,
            invisible_outline: false,
        }
    }
    // Vanilla `entityTranslucent`, as a body or a layer.
    fn translucent(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::BodyTranslucent,
            ..opaque(model, tex_variants, tex_size)
        }
    }

    // Vanilla `RenderTypes.eyes`: an `EyesLayer`, or the dragon's eyes.
    fn eyes(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::EyesTranslucent,
            ..opaque(model, tex_variants, tex_size)
        }
    }

    // Vanilla `EnergySwirlLayer`: the charged creeper's and the powered
    // wither's armor.
    fn swirl(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::SwirlAdditive,
            ..opaque(model, tex_variants, 64)
        }
    }

    // Vanilla `BreezeWindLayer`.
    fn wind(
        model: BakedEntityModel,
        tex_variants: &'static [&'static [ResourceId]],
        tex_size: u32,
    ) -> VariantDef {
        VariantDef {
            overlay_kind: OverlayKind::BreezeWind,
            ..opaque(model, tex_variants, tex_size)
        }
    }

    fn outlined_when_invisible(def: VariantDef) -> VariantDef {
        VariantDef {
            invisible_outline: true,
            ..def
        }
    }

    // Cutout layers over a villager-like base skin (vanilla
    // `VillagerProfessionLayer`, shared by villager and zombie villager):
    // slot 0 = biome type, slot 1 = biome type on the no-hat model (used when
    // the profession texture brings its own hat), slot 2 = profession, slot 3
    // = profession level badge. entity_extras gates slot 0 xor 1 and picks
    // each slot's texture variant. The `bake` parameter takes `no_hat`.
    fn villager_like_overlays(
        bake: fn(bool) -> BakedEntityModel,
        type_tex: &'static [&'static [ResourceId]],
        profession_tex: &'static [&'static [ResourceId]],
        level_tex: &'static [&'static [ResourceId]],
    ) -> Vec<VariantDef> {
        // Slots 0/2/3 share one bake of the hatted model.
        let hatted = bake(false);
        vec![
            opaque(hatted.clone(), type_tex, 64),
            opaque(bake(true), type_tex, 64),
            opaque(hatted.clone(), profession_tex, 64),
            opaque(hatted, level_tex, 64),
        ]
    }

    fn villager_like_baby_overlays(
        bake: fn(bool) -> BakedEntityModel,
        type_tex: &'static [&'static [ResourceId]],
    ) -> Vec<VariantDef> {
        vec![
            opaque(bake(false), type_tex, 64),
            opaque(bake(true), type_tex, 64),
        ]
    }

    // Vanilla `LlamaRenderer`, shared by the trader llama. The variant pool
    // is the four coats chestless, then chested. `LlamaDecorLayer` draws in
    // the equipment pass (`EntityRenderInfo::llama_decor`).
    let llama = |kind| MobDef {
        kind,
        anim: AnimationType::Quadruped,
        adult: vec![
            opaque(entity_model::bake_llama_model(false), LLAMA_TEX, 128),
            opaque(entity_model::bake_llama_model(true), LLAMA_TEX, 128),
        ],
        baby: Some(opaque(
            entity_model::bake_baby_llama_model(),
            LLAMA_BABY_TEX,
            64,
        )),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };

    // Vanilla `PiglinRenderer` and `ZombifiedPiglinRenderer`
    // (`entityTranslucent` models).
    // TODO: `CustomHeadLayer` with `PIGLIN_CUSTOM_HEAD_TRANSFORMS`.
    let piglin = |kind, tex, baby_tex: Option<&'static [&'static [ResourceId]]>| MobDef {
        kind,
        anim: AnimationType::Piglin,
        adult: vec![translucent(entity_model::bake_piglin_model(), tex, 64)],
        baby: baby_tex.map(|tex| translucent(entity_model::bake_baby_piglin_model(), tex, 64)),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };
    // Vanilla `HoglinRenderer` and `ZoglinRenderer` (`AbstractHoglinRenderer`).
    let hoglin = |kind, tex, baby_tex| MobDef {
        kind,
        anim: AnimationType::Hoglin,
        adult: vec![opaque(entity_model::bake_hoglin_model(), tex, 128)],
        baby: Some(opaque(entity_model::bake_baby_hoglin_model(), baby_tex, 64)),
        adult_overlays: vec![],
        baby_overlays: vec![],
    };

    let happy_ghast_ropes = |baby| {
        opaque(
            entity_model::bake_happy_ghast_ropes_model(baby),
            HAPPY_GHAST_ROPES_TEX,
            64,
        )
    };

    let mut defs = vec![
        llama(EntityKind::Llama),
        llama(EntityKind::TraderLlama),
        // Vanilla `MushroomCowRenderer`: the cow meshes.
        // TODO: `MushroomCowMushroomLayer` (three mushroom block models on
        // the back and head) needs block models drawn through the entity
        // pass.
        MobDef {
            kind: EntityKind::Mooshroom,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_cow_model(), MOOSHROOM_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cow_model(),
                MOOSHROOM_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Armadillo,
            anim: AnimationType::Armadillo,
            adult: vec![opaque(
                entity_model::bake_armadillo_model(),
                ARMADILLO_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_armadillo_model(),
                ARMADILLO_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Goat,
            anim: AnimationType::Goat,
            adult: vec![opaque(entity_model::bake_goat_model(), GOAT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_goat_model(),
                GOAT_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        hoglin(EntityKind::Hoglin, HOGLIN_TEX, HOGLIN_BABY_TEX),
        hoglin(EntityKind::Zoglin, ZOGLIN_TEX, ZOGLIN_BABY_TEX),
        // Vanilla `BlazeRenderer`.
        MobDef {
            kind: EntityKind::Blaze,
            anim: AnimationType::Blaze,
            adult: vec![opaque(entity_model::bake_blaze_model(), BLAZE_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Ghast,
            anim: AnimationType::Ghast,
            adult: vec![opaque(entity_model::bake_ghast_model(), GHAST_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `HappyGhastRenderer`. Slot 0 is `RopesLayer`; the harness
        // draws in the equipment pass
        // (`EntityRenderInfo::happy_ghast_harness`).
        MobDef {
            kind: EntityKind::HappyGhast,
            anim: AnimationType::Ghast,
            adult: vec![opaque(
                entity_model::bake_happy_ghast_model(),
                HAPPY_GHAST_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_happy_ghast_model(),
                HAPPY_GHAST_BABY_TEX,
                64,
            )),
            adult_overlays: vec![happy_ghast_ropes(false)],
            baby_overlays: vec![happy_ghast_ropes(true)],
        },
        // Vanilla `StriderRenderer`; the saddle draws in the equipment pass
        // (`EntityRenderInfo::saddle`).
        MobDef {
            kind: EntityKind::Strider,
            anim: AnimationType::Strider,
            adult: vec![opaque(entity_model::bake_strider_model(), STRIDER_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_strider_model(),
                STRIDER_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `EnderDragonRenderer`: the body, then its eyes.
        MobDef {
            kind: EntityKind::EnderDragon,
            anim: AnimationType::EnderDragon,
            adult: vec![opaque(
                entity_model::bake_ender_dragon_model(),
                DRAGON_TEX,
                256,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_ender_dragon_model(),
                DRAGON_EYES_TEX,
                256,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Axolotl,
            anim: AnimationType::Axolotl,
            adult: vec![opaque(entity_model::bake_axolotl_model(), AXOLOTL_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_axolotl_model(),
                AXOLOTL_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::PolarBear,
            anim: AnimationType::PolarBear,
            adult: vec![opaque(
                entity_model::bake_polar_bear_model(),
                POLAR_BEAR_TEX,
                128,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_polar_bear_model(),
                POLAR_BEAR_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Fox,
            anim: AnimationType::Fox,
            adult: vec![opaque(entity_model::bake_fox_model(), FOX_TEX, 48)],
            baby: Some(opaque(
                entity_model::bake_baby_fox_model(),
                FOX_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Panda,
            anim: AnimationType::Panda,
            adult: vec![opaque(entity_model::bake_panda_model(), PANDA_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_panda_model(),
                PANDA_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `BeeStingerLayer` (stingers stuck in players,
        // `BeeStingerModel`). TODO: `BeeFlyingSoundInstance` /
        // `BeeAggressiveSoundInstance`, the looping buzz
        // `postAddEntitySoundInstance` starts per bee; its volume
        // and pitch follow the bee's speed each tick, which the audio engine
        // can't change on a playing sound yet.
        MobDef {
            kind: EntityKind::Bee,
            anim: AnimationType::Bee,
            adult: vec![opaque(entity_model::bake_bee_model(), BEE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_bee_model(),
                BEE_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // A `MobRenderer`, not an `AgeableMobRenderer`: babies draw the adult
        // mesh. TODO: `ParrotOnShoulderLayer` (needs the player's
        // `DATA_SHOULDER_PARROT_LEFT`/`RIGHT`).
        MobDef {
            kind: EntityKind::Parrot,
            anim: AnimationType::Parrot,
            adult: vec![opaque(entity_model::bake_parrot_model(), PARROT_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `DolphinCarryingItemLayer` (the item held in its mouth).
        // TODO: `Dolphin.tick`'s client bubble trail (DOLPHIN particles while
        // fast in water, which needs it in `probes_water`), entity event 38's
        // happy-villager particles when fed, and a stranded dolphin's client
        // hops and turns.
        MobDef {
            kind: EntityKind::Dolphin,
            anim: AnimationType::Dolphin,
            adult: vec![opaque(entity_model::bake_dolphin_model(), DOLPHIN_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_dolphin_model(),
                DOLPHIN_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Turtle,
            anim: AnimationType::Turtle,
            adult: vec![opaque(entity_model::bake_turtle_model(), TURTLE_TEX, 128)],
            // `BabyTurtleModel` draws `entityCutoutCull`: its legs are
            // zero-height planes.
            baby: Some(VariantDef {
                model: entity_model::bake_baby_turtle_model(),
                tex_variants: TURTLE_BABY_TEX,
                tex_size: 16,
                overlay_kind: OverlayKind::OpaqueCulled,
                invisible_outline: false,
            }),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Pig,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_pig_model(), PIG_ADULT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_pig_model(),
                PIG_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Cow,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_cow_model(), COW_ADULT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cow_model(),
                COW_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Chicken,
            anim: AnimationType::Chicken,
            adult: vec![
                opaque(entity_model::bake_chicken_model(), CHICKEN_NORMAL_TEX, 64),
                opaque(
                    entity_model::bake_cold_chicken_model(),
                    CHICKEN_COLD_TEX,
                    64,
                ),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_chicken_model(),
                CHICKEN_BABY_TEX,
                16,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Sheep,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(
                entity_model::bake_sheep_model(),
                SHEEP_ADULT_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_sheep_model(),
                SHEEP_BABY_TEX,
                64,
            )),
            adult_overlays: vec![
                opaque(
                    entity_model::bake_sheep_wool_undercoat_model(),
                    SHEEP_WOOL_UNDERCOAT_TEX,
                    64,
                ),
                outlined_when_invisible(opaque(
                    entity_model::bake_sheep_wool_model(),
                    SHEEP_WOOL_TEX,
                    64,
                )),
            ],
            baby_overlays: vec![outlined_when_invisible(opaque(
                entity_model::bake_baby_sheep_wool_model(),
                SHEEP_BABY_WOOL_TEX,
                64,
            ))],
        },
        MobDef {
            kind: EntityKind::Player,
            anim: AnimationType::Humanoid,
            // `DefaultPlayerSkin`'s skins in its order, slim then wide;
            // picked per player (effective_variant_index).
            adult: vec![
                opaque(
                    entity_model::bake_player_model(true),
                    &default_skin::TEXTURES[..default_skin::SLIM_COUNT],
                    64,
                ),
                opaque(
                    entity_model::bake_player_model(false),
                    &default_skin::TEXTURES[default_skin::SLIM_COUNT..],
                    64,
                ),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Zombie,
            anim: AnimationType::Zombie,
            adult: vec![opaque(entity_model::bake_zombie_model(), ZOMBIE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                ZOMBIE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Husk,
            anim: AnimationType::Zombie,
            adult: vec![opaque(entity_model::bake_husk_model(), HUSK_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                HUSK_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Drowned,
            anim: AnimationType::Zombie,
            adult: vec![opaque(
                entity_model::bake_drowned_model(0.0),
                DROWNED_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_model(),
                DROWNED_BABY_TEX,
                64,
            )),
            adult_overlays: vec![opaque(
                entity_model::bake_drowned_model(0.25),
                DROWNED_OUTER_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_drowned_outer_model(),
                DROWNED_OUTER_BABY_TEX,
                64,
            )],
        },
        MobDef {
            kind: EntityKind::ZombieVillager,
            anim: AnimationType::Zombie,
            adult: vec![opaque(
                entity_model::bake_zombie_villager_model(false),
                ZOMBIE_VILLAGER_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_zombie_villager_model(false),
                ZOMBIE_VILLAGER_BABY_TEX,
                64,
            )),
            adult_overlays: villager_like_overlays(
                entity_model::bake_zombie_villager_model,
                ZOMBIE_VILLAGER_TYPE_TEX,
                ZOMBIE_VILLAGER_PROFESSION_TEX,
                ZOMBIE_VILLAGER_LEVEL_TEX,
            ),
            baby_overlays: villager_like_baby_overlays(
                entity_model::bake_baby_zombie_villager_model,
                ZOMBIE_VILLAGER_BABY_TYPE_TEX,
            ),
        },
        piglin(EntityKind::Piglin, PIGLIN_TEX, Some(PIGLIN_BABY_TEX)),
        // `PiglinRenderer.getTextureLocation` picks the brute texture first;
        // brutes are never babies.
        piglin(EntityKind::PiglinBrute, PIGLIN_BRUTE_TEX, None),
        piglin(
            EntityKind::ZombifiedPiglin,
            ZOMBIFIED_PIGLIN_TEX,
            Some(ZOMBIFIED_PIGLIN_BABY_TEX),
        ),
        MobDef {
            kind: EntityKind::Skeleton,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(
                entity_model::bake_skeleton_model(),
                SKELETON_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::WitherSkeleton,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(
                entity_model::bake_wither_skeleton_model(),
                WITHER_SKELETON_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Stray,
            anim: AnimationType::Skeleton,
            adult: vec![opaque(entity_model::bake_skeleton_model(), STRAY_TEX, 64)],
            baby: None,
            adult_overlays: vec![opaque(
                entity_model::bake_skeleton_clothing_model(0.25),
                STRAY_OVERLAY_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Bogged,
            anim: AnimationType::Skeleton,
            // Variant 0 = mushrooms, 1 = sheared (empty mushroom parts).
            // TODO: replace with a per-part visibility mask (vanilla
            // `mushrooms.visible = !isSheared`) instead of a second baked
            // model; would also drop the cubeless overlay padding.
            adult: vec![
                opaque(entity_model::bake_bogged_model(false), BOGGED_TEX, 64),
                opaque(entity_model::bake_bogged_model(true), BOGGED_TEX, 64),
            ],
            baby: None,
            adult_overlays: vec![opaque(
                entity_model::bake_bogged_clothing_model(),
                BOGGED_OVERLAY_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Creeper,
            anim: AnimationType::Quadruped,
            adult: vec![opaque(entity_model::bake_creeper_model(), CREEPER_TEX, 64)],
            baby: None,
            // Slot 0: charged-creeper energy swirl (additive, scrolling), shown
            // only when `powered` (gated via overlay_tints in entity_extras).
            adult_overlays: vec![swirl(entity_model::bake_creeper_model(), CREEPER_ARMOR_TEX)],
            baby_overlays: vec![],
        },
        // Slot 0: `WitherArmorLayer`, shown while powered.
        MobDef {
            kind: EntityKind::Wither,
            anim: AnimationType::Wither,
            adult: vec![opaque(entity_model::bake_wither_model(), WITHER_TEX, 64)],
            baby: None,
            adult_overlays: vec![swirl(
                entity_model::bake_wither_armor_model(),
                WITHER_ARMOR_TEX,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Villager,
            anim: AnimationType::Villager,
            adult: vec![opaque(
                entity_model::bake_villager_model(false),
                VILLAGER_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_villager_model(false),
                VILLAGER_BABY_TEX,
                64,
            )),
            // TODO: CustomHeadLayer (worn head items) and CrossedArmsItemLayer
            // (held item) need a held-item layer first.
            adult_overlays: villager_like_overlays(
                entity_model::bake_villager_model,
                VILLAGER_TYPE_TEX,
                VILLAGER_PROFESSION_TEX,
                VILLAGER_LEVEL_TEX,
            ),
            baby_overlays: villager_like_baby_overlays(
                entity_model::bake_baby_villager_model,
                VILLAGER_BABY_TYPE_TEX,
            ),
        },
        MobDef {
            kind: EntityKind::Spider,
            anim: AnimationType::Spider,
            adult: vec![opaque(entity_model::bake_spider_model(), SPIDER_TEX, 64)],
            baby: None,
            // Slot 0: glowing eyes (translucent, full-bright), always visible.
            adult_overlays: vec![eyes(entity_model::bake_spider_model(), SPIDER_EYES_TEX, 64)],
            baby_overlays: vec![],
        },
        // Vanilla `CaveSpiderRenderer`: the spider's renderer with the
        // 0.7-scaled model, its own texture and the same eyes layer.
        MobDef {
            kind: EntityKind::CaveSpider,
            anim: AnimationType::Spider,
            adult: vec![opaque(
                entity_model::bake_cave_spider_model(),
                CAVE_SPIDER_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_cave_spider_model(),
                SPIDER_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // Vanilla `SilverfishRenderer`.
        MobDef {
            kind: EntityKind::Silverfish,
            anim: AnimationType::Silverfish,
            adult: vec![opaque(
                entity_model::bake_silverfish_model(),
                SILVERFISH_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `RavagerRenderer`: no layers.
        MobDef {
            kind: EntityKind::Ravager,
            anim: AnimationType::Ravager,
            adult: vec![opaque(entity_model::bake_ravager_model(), RAVAGER_TEX, 128)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `EndermiteRenderer`: no layers.
        MobDef {
            kind: EntityKind::Endermite,
            anim: AnimationType::Endermite,
            adult: vec![opaque(
                entity_model::bake_endermite_model(),
                ENDERMITE_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Vanilla `TadpoleRenderer`: no layers.
        MobDef {
            kind: EntityKind::Tadpole,
            anim: AnimationType::Tadpole,
            adult: vec![opaque(entity_model::bake_tadpole_model(), TADPOLE_TEX, 16)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Vex,
            anim: AnimationType::Vex,
            adult: vec![translucent(entity_model::bake_vex_model(), VEX_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Enderman,
            anim: AnimationType::Enderman,
            adult: vec![opaque(
                entity_model::bake_enderman_model(),
                ENDERMAN_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![eyes(
                entity_model::bake_enderman_model(),
                ENDERMAN_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Slime,
            anim: AnimationType::Static,
            adult: vec![opaque(
                entity_model::bake_slime_inner_model(),
                SLIME_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![VariantDef {
                model: entity_model::bake_slime_outer_model(),
                tex_variants: SLIME_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: true,
            }],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::MagmaCube,
            anim: AnimationType::MagmaCube,
            adult: vec![opaque(
                entity_model::bake_magma_cube_model(),
                MAGMA_CUBE_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Witch,
            anim: AnimationType::Witch,
            adult: vec![opaque(entity_model::bake_witch_model(), WITCH_TEX, 64)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: wolf armor layer (needs the equipment-asset pipeline).
        MobDef {
            kind: EntityKind::Wolf,
            anim: AnimationType::Wolf,
            adult: vec![opaque(entity_model::bake_wolf_model(), WOLF_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_wolf_model(),
                WOLF_BABY_TEX,
                32,
            )),
            // Slot 0: dye-tinted collar, tame only.
            adult_overlays: vec![opaque(
                entity_model::bake_wolf_collar_model(),
                WOLF_COLLAR_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_wolf_model(),
                WOLF_COLLAR_BABY_TEX,
                32,
            )],
        },
        MobDef {
            kind: EntityKind::Cat,
            anim: AnimationType::Feline,
            adult: vec![opaque(entity_model::bake_cat_model(), CAT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_cat_model(),
                CAT_BABY_TEX,
                32,
            )),
            // Slot 0: dye-tinted collar, tame only (its bake is inflated /
            // rescaled per vanilla's collar layers).
            adult_overlays: vec![opaque(
                entity_model::bake_cat_collar_model(),
                CAT_COLLAR_TEX,
                64,
            )],
            baby_overlays: vec![opaque(
                entity_model::bake_baby_cat_collar_model(),
                CAT_COLLAR_BABY_TEX,
                32,
            )],
        },
        MobDef {
            kind: EntityKind::Ocelot,
            anim: AnimationType::Feline,
            adult: vec![opaque(entity_model::bake_ocelot_model(), OCELOT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_ocelot_model(),
                OCELOT_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Rabbit,
            anim: AnimationType::Rabbit,
            adult: vec![opaque(entity_model::bake_rabbit_model(), RABBIT_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_rabbit_model(),
                RABBIT_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: saddle and horse-armor equipment layers.
        MobDef {
            kind: EntityKind::Horse,
            anim: AnimationType::Equine,
            adult: vec![opaque(entity_model::bake_horse_model(), HORSE_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                HORSE_BABY_TEX,
                64,
            )),
            // Slot 0: markings (vanilla `entityTranslucent`), gated on
            // markings != NONE.
            adult_overlays: vec![VariantDef {
                model: entity_model::bake_horse_model(),
                tex_variants: HORSE_MARKINGS_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: false,
            }],
            baby_overlays: vec![VariantDef {
                model: entity_model::bake_baby_horse_model(),
                tex_variants: HORSE_MARKINGS_BABY_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::BodyTranslucent,
                invisible_outline: false,
            }],
        },
        MobDef {
            kind: EntityKind::Donkey,
            anim: AnimationType::Equine,
            // Variant 0 = no chest, 1 = chest; the single baby bake absorbs
            // both through `base_variant`'s pool clamp.
            adult: vec![
                opaque(entity_model::bake_donkey_model(0.87, false), DONKEY_TEX, 64),
                opaque(entity_model::bake_donkey_model(0.87, true), DONKEY_TEX, 64),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_donkey_model(),
                DONKEY_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Mule,
            anim: AnimationType::Equine,
            adult: vec![
                opaque(entity_model::bake_donkey_model(0.92, false), MULE_TEX, 64),
                opaque(entity_model::bake_donkey_model(0.92, true), MULE_TEX, 64),
            ],
            baby: Some(opaque(
                entity_model::bake_baby_donkey_model(),
                MULE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::SkeletonHorse,
            anim: AnimationType::Equine,
            adult: vec![opaque(
                entity_model::bake_undead_horse_model(),
                SKELETON_HORSE_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                SKELETON_HORSE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::ZombieHorse,
            anim: AnimationType::Equine,
            adult: vec![opaque(
                entity_model::bake_undead_horse_model(),
                ZOMBIE_HORSE_TEX,
                64,
            )],
            baby: Some(opaque(
                entity_model::bake_baby_horse_model(),
                ZOMBIE_HORSE_BABY_TEX,
                64,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Squid,
            anim: AnimationType::Squid,
            adult: vec![opaque(entity_model::bake_squid_model(), SQUID_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_squid_model(),
                SQUID_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // The glow itself is free (the entity pipeline is unlit/fullbright);
        // the post-hurt dimming rides base_tint.
        MobDef {
            kind: EntityKind::GlowSquid,
            anim: AnimationType::Squid,
            adult: vec![opaque(entity_model::bake_squid_model(), GLOW_SQUID_TEX, 64)],
            baby: Some(opaque(
                entity_model::bake_baby_squid_model(),
                GLOW_SQUID_BABY_TEX,
                32,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Bat,
            anim: AnimationType::Bat,
            // Backface-culled: the bat's zero-depth quads are coplanar
            // front/back pairs (vanilla `entityCutoutCull`).
            adult: vec![VariantDef {
                model: entity_model::bake_bat_model(),
                tex_variants: BAT_TEX,
                tex_size: 32,
                overlay_kind: OverlayKind::OpaqueCulled,
                invisible_outline: false,
            }],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        MobDef {
            kind: EntityKind::Sniffer,
            anim: AnimationType::Sniffer,
            adult: vec![opaque(entity_model::bake_sniffer_model(), SNIFFER_TEX, 192)],
            baby: Some(opaque(
                entity_model::bake_snifflet_model(),
                SNIFFLET_TEX,
                128,
            )),
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `ItemInHandLayer` (the held item) needs a held-item layer.
        MobDef {
            kind: EntityKind::Allay,
            anim: AnimationType::Allay,
            adult: vec![translucent(entity_model::bake_allay_model(), ALLAY_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `SnowGolemHeadLayer` (the carved pumpkin) needs block models
        // rendered inside an entity pose, and the pumpkin flag (bit 0x10 of
        // `DATA_PUMPKIN_ID`) tracked.
        MobDef {
            kind: EntityKind::SnowGolem,
            anim: AnimationType::SnowGolem,
            adult: vec![opaque(
                entity_model::bake_snow_golem_model(),
                SNOW_GOLEM_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = weathering state. TODO: `ItemInHandLayer`,
        // `BlockDecorationLayer` (the antenna block) and `CustomHeadLayer`
        // need held-item and block-model layers.
        MobDef {
            kind: EntityKind::CopperGolem,
            anim: AnimationType::CopperGolem,
            adult: vec![opaque(
                entity_model::bake_copper_golem_model(),
                COPPER_GOLEM_TEX,
                64,
            )],
            baby: None,
            // Slot 0: the glowing eyes, same variant as the body.
            adult_overlays: vec![eyes(
                entity_model::bake_copper_golem_model(),
                COPPER_GOLEM_EYES_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // TODO: `CustomHeadLayer` and `CrossedArmsItemLayer` need a
        // held-item layer, as on the villager.
        MobDef {
            kind: EntityKind::WanderingTrader,
            anim: AnimationType::Villager,
            adult: vec![opaque(
                entity_model::bake_villager_model(false),
                WANDERING_TRADER_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Slot 0: the inner cube, drawn before the shell. TODO: a contained
        // block replaces the inner cube, which needs block models rendered
        // inside an entity pose; a worn skull needs `CustomHeadLayer`; the lit
        // fuse's white flash needs an overlay flash.
        MobDef {
            kind: EntityKind::SulfurCube,
            anim: AnimationType::Static,
            adult: vec![translucent(
                entity_model::bake_sulfur_cube_model(false, false),
                SULFUR_CUBE_OUTER_TEX,
                128,
            )],
            baby: Some(translucent(
                entity_model::bake_sulfur_cube_model(true, false),
                SULFUR_CUBE_OUTER_SMALL_TEX,
                64,
            )),
            adult_overlays: vec![translucent(
                entity_model::bake_sulfur_cube_model(false, true),
                SULFUR_CUBE_INNER_TEX,
                128,
            )],
            baby_overlays: vec![translucent(
                entity_model::bake_sulfur_cube_model(true, true),
                SULFUR_CUBE_INNER_SMALL_TEX,
                64,
            )],
        },
        MobDef {
            kind: EntityKind::Cod,
            anim: AnimationType::Fish,
            adult: vec![opaque(entity_model::bake_cod_model(), COD_TEX, 32)],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = size (small/medium/large), three root-scaled bakes.
        MobDef {
            kind: EntityKind::Salmon,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(entity_model::bake_salmon_model(0.5), SALMON_TEX, 32),
                opaque(entity_model::bake_salmon_model(1.0), SALMON_TEX, 32),
                opaque(entity_model::bake_salmon_model(1.5), SALMON_TEX, 32),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // Variant = shape; the dye-tinted pattern layer picks the matching
        // shape slot (0 small / 1 large, xor-gated in entity_extras).
        MobDef {
            kind: EntityKind::TropicalFish,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(
                    entity_model::bake_tropical_fish_model(false, 0.0),
                    TROPICAL_A_TEX,
                    32,
                ),
                opaque(
                    entity_model::bake_tropical_fish_model(true, 0.0),
                    TROPICAL_B_TEX,
                    32,
                ),
            ],
            baby: None,
            adult_overlays: vec![
                opaque(
                    entity_model::bake_tropical_fish_model(false, 0.008),
                    TROPICAL_A_PATTERN_TEX,
                    32,
                ),
                opaque(
                    entity_model::bake_tropical_fish_model(true, 0.008),
                    TROPICAL_B_PATTERN_TEX,
                    32,
                ),
            ],
            baby_overlays: vec![],
        },
        // Variant = puff state (three meshes).
        MobDef {
            kind: EntityKind::Pufferfish,
            anim: AnimationType::Fish,
            adult: vec![
                opaque(entity_model::bake_pufferfish_model(0), PUFFERFISH_TEX, 32),
                opaque(entity_model::bake_pufferfish_model(1), PUFFERFISH_TEX, 32),
                opaque(entity_model::bake_pufferfish_model(2), PUFFERFISH_TEX, 32),
            ],
            baby: None,
            adult_overlays: vec![],
            baby_overlays: vec![],
        },
        // TODO: `IronGolemFlowerLayer` (the offered poppy) needs block models
        // rendered inside an entity pose.
        MobDef {
            kind: EntityKind::IronGolem,
            anim: AnimationType::Golem,
            adult: vec![opaque(
                entity_model::bake_iron_golem_model(),
                IRON_GOLEM_TEX,
                128,
            )],
            baby: None,
            // Slot 0: crack overlay, gated on health in entity_extras.
            adult_overlays: vec![opaque(
                entity_model::bake_iron_golem_model(),
                IRON_GOLEM_CRACKINESS_TEX,
                128,
            )],
            baby_overlays: vec![],
        },
    ];
    // Each falls back to its name on 1.21.11 and older.
    const ARROW_TEX: &[&[ResourceId]] = &[
        &[resource_id!(
            "minecraft:textures/entity/projectiles/arrow.png"
        )],
        &[
            resource_id!("minecraft:textures/entity/projectiles/arrow_tipped.png"),
            resource_id!("minecraft:textures/entity/projectiles/tipped_arrow.png"),
        ],
    ];
    const SPECTRAL_ARROW_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/projectiles/arrow_spectral.png"),
        resource_id!("minecraft:textures/entity/projectiles/spectral_arrow.png"),
    ]];
    const END_CRYSTAL_TEX: &[&[ResourceId]] = tex_table!("end_crystal" => "end_crystal");
    // The texture was `spit.png` on 1.21.11 and older.
    const LLAMA_SPIT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/llama/llama_spit.png"),
        resource_id!("minecraft:textures/entity/llama/spit.png"),
    ]];
    const MINECART_TEX: &[&[ResourceId]] = tex_table!("minecart" => "minecart");
    const EVOKER_FANGS_TEX: &[&[ResourceId]] = tex_table!("illager" => "evoker_fangs");
    const SHULKER_BULLET_TEX: &[&[ResourceId]] = tex_table!("shulker" => "spark");
    // `CushionRenderer.TEXTURES_BY_COLOR`, in `DyeColor` id order.
    const CUSHION_TEX: &[&[ResourceId]] = tex_table!("cushion" => "white_cushion",
        "orange_cushion", "magenta_cushion", "light_blue_cushion", "yellow_cushion",
        "lime_cushion", "pink_cushion", "gray_cushion", "light_gray_cushion", "cyan_cushion",
        "purple_cushion", "blue_cushion", "brown_cushion", "green_cushion", "red_cushion",
        "black_cushion");
    const LEASH_KNOT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/lead_knot/lead_knot.png"),
        resource_id!("minecraft:textures/entity/lead_knot.png"),
    ]];
    const PILLAGER_TEX: &[&[ResourceId]] = tex_table!("illager" => "pillager");
    const VINDICATOR_TEX: &[&[ResourceId]] = tex_table!("illager" => "vindicator");
    const EVOKER_TEX: &[&[ResourceId]] = tex_table!("illager" => "evoker");
    const ILLUSIONER_TEX: &[&[ResourceId]] = tex_table!("illager" => "illusioner");
    const PHANTOM_TEX: &[&[ResourceId]] = tex_table!("phantom" => "phantom");
    const PHANTOM_EYES_TEX: &[&[ResourceId]] = tex_table!("phantom" => "phantom_eyes");
    const GUARDIAN_TEX: &[&[ResourceId]] = tex_table!("guardian" => "guardian");
    const CREAKING_TEX: &[&[ResourceId]] = tex_table!("creaking" => "creaking");
    const BREEZE_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze");
    const BREEZE_WIND_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze_wind");
    const BREEZE_EYES_TEX: &[&[ResourceId]] = tex_table!("breeze" => "breeze_eyes");
    const WIND_CHARGE_TEX: &[&[ResourceId]] = &[&[resource_id!(
        "minecraft:textures/entity/projectiles/wind_charge.png"
    )]];
    const WARDEN_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden");
    const WARDEN_BIOLUMINESCENT_TEX: &[&[ResourceId]] =
        tex_table!("warden" => "warden_bioluminescent_layer");
    const WARDEN_SPOTS_1_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_pulsating_spots_1");
    const WARDEN_SPOTS_2_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_pulsating_spots_2");
    const WARDEN_HEART_TEX: &[&[ResourceId]] = tex_table!("warden" => "warden_heart");
    const CREAKING_EYES_TEX: &[&[ResourceId]] = tex_table!("creaking" => "creaking_eyes");
    const ELDER_GUARDIAN_TEX: &[&[ResourceId]] = tex_table!("guardian" => "guardian_elder");
    const TRIDENT_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/trident/trident.png"),
        resource_id!("minecraft:textures/entity/trident.png"),
    ]];
    const ARMOR_STAND_TEX: &[&[ResourceId]] = &[&[
        resource_id!("minecraft:textures/entity/armorstand/armorstand.png"),
        resource_id!("minecraft:textures/entity/armorstand/wood.png"),
    ]];
    let single = |kind, anim, adult| MobDef {
        kind,
        anim,
        adult: vec![adult],
        baby: None,
        adult_overlays: vec![],
        baby_overlays: vec![],
    };
    // The `IllagerRenderer`s; only the illusioner shows the hat.
    // TODO: `CustomHeadLayer` (a raid captain's banner).
    let illager = |kind, tex, hat| {
        single(
            kind,
            AnimationType::Illager,
            opaque(entity_model::bake_illager_model(hat), tex, 64),
        )
    };
    defs.extend([
        // `TippableArrowRenderer` (variant 1 tipped) and
        // `SpectralArrowRenderer`.
        single(
            EntityKind::Arrow,
            AnimationType::Arrow,
            opaque(entity_model::bake_arrow_model(), ARROW_TEX, 32),
        ),
        single(
            EntityKind::SpectralArrow,
            AnimationType::Arrow,
            opaque(entity_model::bake_arrow_model(), SPECTRAL_ARROW_TEX, 32),
        ),
        single(
            EntityKind::Trident,
            AnimationType::Static,
            opaque(entity_model::bake_trident_model(), TRIDENT_TEX, 32),
        ),
        illager(EntityKind::Pillager, PILLAGER_TEX, false),
        illager(EntityKind::Vindicator, VINDICATOR_TEX, false),
        illager(EntityKind::Evoker, EVOKER_TEX, false),
        illager(EntityKind::Illusioner, ILLUSIONER_TEX, true),
        // `GiantMobRenderer`.
        // TODO: its `HumanoidArmorLayer` (`GIANT_ARMOR`, the armour meshes
        // scaled by 6).
        single(
            EntityKind::Giant,
            AnimationType::Zombie,
            opaque(entity_model::bake_giant_model(), ZOMBIE_TEX, 64),
        ),
        // `PhantomRenderer` and its `PhantomEyesLayer`.
        MobDef {
            adult_overlays: vec![eyes(
                entity_model::bake_phantom_model(),
                PHANTOM_EYES_TEX,
                64,
            )],
            ..single(
                EntityKind::Phantom,
                AnimationType::Phantom,
                opaque(entity_model::bake_phantom_model(), PHANTOM_TEX, 64),
            )
        },
        // `WardenRenderer` and its five `LivingEntityEmissiveLayer`s, each a
        // mesh of only its own parts, faded by `warden_layer_alphas`.
        // TODO: `entityTranslucentEmissive` writes depth; the eyes pipeline
        // these draw with doesn't.
        MobDef {
            adult_overlays: vec![
                eyes(
                    entity_model::bake_warden_bioluminescent_model(),
                    WARDEN_BIOLUMINESCENT_TEX,
                    128,
                ),
                eyes(
                    entity_model::bake_warden_pulsating_spots_model(),
                    WARDEN_SPOTS_1_TEX,
                    128,
                ),
                eyes(
                    entity_model::bake_warden_pulsating_spots_model(),
                    WARDEN_SPOTS_2_TEX,
                    128,
                ),
                eyes(entity_model::bake_warden_tendrils_model(), WARDEN_TEX, 128),
                eyes(
                    entity_model::bake_warden_heart_model(),
                    WARDEN_HEART_TEX,
                    128,
                ),
            ],
            ..single(
                EntityKind::Warden,
                AnimationType::Warden,
                opaque(entity_model::bake_warden_model(), WARDEN_TEX, 128),
            )
        },
        // `CreakingRenderer` and its `LivingEntityEmissiveLayer` eyes.
        // TODO: the eyes still draw while it's invisible (`alwaysVisible`).
        MobDef {
            adult_overlays: vec![eyes(
                entity_model::bake_creaking_eyes_model(),
                CREAKING_EYES_TEX,
                64,
            )],
            ..single(
                EntityKind::Creaking,
                AnimationType::Creaking,
                opaque(entity_model::bake_creaking_model(), CREAKING_TEX, 64),
            )
        },
        // `BreezeRenderer`: the wind and eyes layers draw in the order they
        // were added.
        MobDef {
            adult_overlays: vec![
                wind(entity_model::bake_breeze_wind_model(), BREEZE_WIND_TEX, 128),
                eyes(entity_model::bake_breeze_eyes_model(), BREEZE_EYES_TEX, 32),
            ],
            ..single(
                EntityKind::Breeze,
                AnimationType::Breeze,
                translucent(entity_model::bake_breeze_model(), BREEZE_TEX, 32),
            )
        },
        // `WindChargeRenderer`, for the player's charge and the breeze's.
        single(
            EntityKind::WindCharge,
            AnimationType::WindCharge,
            wind(entity_model::bake_wind_charge_model(), WIND_CHARGE_TEX, 64),
        ),
        single(
            EntityKind::BreezeWindCharge,
            AnimationType::WindCharge,
            wind(entity_model::bake_wind_charge_model(), WIND_CHARGE_TEX, 64),
        ),
        // `GuardianRenderer` and `ElderGuardianRenderer`.
        single(
            EntityKind::Guardian,
            AnimationType::Guardian,
            opaque(entity_model::bake_guardian_model(false), GUARDIAN_TEX, 64),
        ),
        single(
            EntityKind::ElderGuardian,
            AnimationType::Guardian,
            opaque(
                entity_model::bake_guardian_model(true),
                ELDER_GUARDIAN_TEX,
                64,
            ),
        ),
        single(
            EntityKind::Cushion,
            AnimationType::Static,
            opaque(entity_model::bake_cushion_model(), CUSHION_TEX, 64),
        ),
        single(
            EntityKind::LeashKnot,
            AnimationType::Static,
            opaque(entity_model::bake_leash_knot_model(), LEASH_KNOT_TEX, 32),
        ),
        single(
            EntityKind::LlamaSpit,
            AnimationType::Static,
            opaque(entity_model::bake_llama_spit_model(), LLAMA_SPIT_TEX, 64),
        ),
        single(
            EntityKind::EvokerFangs,
            AnimationType::EvokerFangs,
            opaque(
                entity_model::bake_evoker_fangs_model(),
                EVOKER_FANGS_TEX,
                64,
            ),
        ),
        // `ShulkerBulletRenderer`: the core, and the glow `entityTranslucent`
        // over it.
        MobDef {
            kind: EntityKind::ShulkerBullet,
            anim: AnimationType::Static,
            adult: vec![opaque(
                entity_model::bake_shulker_bullet_model(),
                SHULKER_BULLET_TEX,
                64,
            )],
            baby: None,
            adult_overlays: vec![translucent(
                entity_model::bake_shulker_bullet_glow_model(),
                SHULKER_BULLET_TEX,
                64,
            )],
            baby_overlays: vec![],
        },
        // `SkullModelBase`: `entityTranslucent`.
        single(
            EntityKind::WitherSkull,
            AnimationType::Static,
            translucent(entity_model::bake_wither_skull_model(), WITHER_TEX, 64),
        ),
        // `EndCrystalRenderer`.
        single(
            EntityKind::EndCrystal,
            AnimationType::EndCrystal,
            opaque(entity_model::bake_end_crystal_model(), END_CRYSTAL_TEX, 64),
        ),
        // A small stand draws the `ARMOR_STAND_SMALL` mesh (`isBaby` is
        // `isSmall`).
        MobDef {
            baby: Some(opaque(
                entity_model::bake_armor_stand_model(true),
                ARMOR_STAND_TEX,
                64,
            )),
            ..single(
                EntityKind::ArmorStand,
                AnimationType::ArmorStand,
                opaque(
                    entity_model::bake_armor_stand_model(false),
                    ARMOR_STAND_TEX,
                    64,
                ),
            )
        },
    ]);
    // `MinecartRenderer` and `TntMinecartRenderer`: one model, baked once; the
    // non-living pass draws the contents.
    let minecart = entity_model::bake_minecart_model();
    defs.extend(MINECART_KINDS.into_iter().map(|kind| {
        single(
            kind,
            AnimationType::Static,
            opaque(minecart.clone(), MINECART_TEX, 64),
        )
    }));
    defs.extend(BOATS.into_iter().map(|(kind, tex)| {
        let (model, water_patch) = entity_model::bake_boat(kind);
        let tex_size = if crate::entity::is_chest_boat(kind) {
            128
        } else {
            64
        };
        // Only boats have a water patch (`BoatRenderer.submitTypeAdditions`);
        // drawn into depth alone, it reuses the boat's texture.
        MobDef {
            kind,
            anim: AnimationType::Boat,
            adult: vec![opaque(model, tex, tex_size)],
            baby: None,
            adult_overlays: water_patch
                .map(|patch| VariantDef {
                    overlay_kind: OverlayKind::WaterMask,
                    ..opaque(patch, tex, tex_size)
                })
                .into_iter()
                .collect(),
            baby_overlays: vec![],
        }
    }));
    defs
}

impl EntityRenderer {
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
            None,
        );

        let [
            translucent_culled_pipeline,
            pipeline,
            culled_pipeline,
            body_translucent_pipeline,
            eyes_pipeline,
            swirl_pipeline,
            water_mask_pipeline,
        ] = create_pipelines(device, targets, pipeline_layout);
        let outline_pipelines = [rhi::CullMode::None, rhi::CullMode::Back]
            .map(|cull_mode| create_outline_pipeline(device, pipeline_layout, cull_mode));

        let defs = mob_definitions();

        let camera_uniforms = |label| {
            util::create_uniform_sets(
                device,
                camera_layout,
                size_of::<CameraUniform>() as u64,
                label,
            )
        };
        let (camera_sets, camera_buffers) = camera_uniforms("entity_camera_uniform");
        let (gui_camera_sets, gui_camera_buffers) = camera_uniforms("entity_gui_camera_uniform");
        // Per-instance data is a vertex buffer (bound at binding 1), not an
        // SSBO: MoltenVK can't translate a storage-buffer read in a vertex
        // shader.
        let instances = |label| {
            util::create_per_frame_host_buffers(
                device,
                (MAX_INSTANCES * size_of::<EntityInstance>()) as u64,
                rhi::BufferUsages::VERTEX,
                label,
            )
        };
        let instance_buffers = instances("entity_instances");
        let shadow_instance_buffers = instances("entity_shadow_instances");
        let gui_instance_buffers = instances("entity_gui_instances");

        let texture_sampler = rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST);
        let texture_sampler_repeat =
            rhi::backend::create_sampler(device, &rhi::SamplerDesc::NEAREST_REPEAT);
        let armor_assets = load_armor_assets(device, texture_layout, texture_sampler, resources);
        let armor_meshes = build_armor_meshes(device);
        let spin_attack = build_variants(
            device,
            texture_layout,
            texture_sampler,
            texture_sampler_repeat,
            resources,
            VariantDef {
                model: entity_model::bake_spin_attack_model(),
                tex_variants: SPIN_ATTACK_TEX,
                tex_size: 64,
                overlay_kind: OverlayKind::Opaque,
                invisible_outline: false,
            },
        )
        .remove(0);

        let mut mobs = HashMap::new();

        for def in defs {
            let mut build = |v: VariantDef| {
                build_variants(
                    device,
                    texture_layout,
                    texture_sampler,
                    texture_sampler_repeat,
                    resources,
                    v,
                )
            };
            let adult_variants: Vec<MobVariant> =
                def.adult.into_iter().flat_map(&mut build).collect();
            let baby_variants = def.baby.map(build);
            let mut adult_overlays: Vec<Vec<MobVariant>> =
                def.adult_overlays.into_iter().map(&mut build).collect();
            let mut baby_overlays: Vec<Vec<MobVariant>> =
                def.baby_overlays.into_iter().map(&mut build).collect();

            link_overlays(&adult_variants, &mut adult_overlays);
            if let Some(baby) = &baby_variants {
                link_overlays(baby, &mut baby_overlays);
            }

            if let Some(n) = expected_variant_count(def.kind) {
                assert_eq!(
                    adult_variants.len(),
                    n,
                    "{:?} adult variant pool != variant order length",
                    def.kind
                );
                if let Some(baby) = &baby_variants {
                    assert_eq!(
                        baby.len(),
                        n,
                        "{:?} baby variant pool != variant order length",
                        def.kind
                    );
                }
            }

            mobs.insert(
                def.kind,
                MobEntry {
                    adult_variants,
                    baby_variants,
                    adult_overlays,
                    baby_overlays,
                    anim: def.anim,
                },
            );
        }

        Self {
            pipeline,
            culled_pipeline,
            translucent_culled_pipeline,
            body_translucent_pipeline,
            eyes_pipeline,
            swirl_pipeline,
            water_mask_pipeline,
            water_mask_records: Vec::new(),
            outline_pipelines,
            outline_records: Default::default(),
            pack_layers: Default::default(),
            instance_count: 0,
            pipeline_layout,
            camera_layout,
            texture_layout,
            camera_sets,
            camera_buffers,
            lightmap_set: lightmap.group,
            pack_binding: None,
            instance_buffers,
            shadow_instance_buffers,
            gui_camera_sets,
            gui_camera_buffers,
            gui_instance_buffers,
            texture_sampler,
            texture_sampler_repeat,
            mobs,
            armor_assets,
            armor_meshes,
            spin_attack,
            player_skins: HashMap::new(),
        }
    }

    pub fn reload_armor_assets(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        destroy_armor_assets(device, &mut self.armor_assets);
        self.armor_assets =
            load_armor_assets(device, self.texture_layout, self.texture_sampler, resources);
    }

    /// Refresh fixed sheets without discarding player skins or model buffers.
    /// The caller has retired in-flight draws before replacing bindings.
    pub fn reload_textures(
        &mut self,
        device: &rhi::backend::Device,
        resources: &dyn ResourceManager,
    ) {
        let variants = self
            .mobs
            .values_mut()
            .flat_map(|entry| {
                entry
                    .adult_variants
                    .iter_mut()
                    .chain(entry.baby_variants.iter_mut().flatten())
                    .chain(entry.adult_overlays.iter_mut().flatten())
                    .chain(entry.baby_overlays.iter_mut().flatten())
            })
            .chain([&mut self.spin_attack]);
        for variant in variants {
            let texture = load_entity_texture(
                device,
                resources,
                variant.texture_keys,
                variant.fallback_size,
            );
            let sampler = match variant.overlay_kind {
                OverlayKind::SwirlAdditive | OverlayKind::BreezeWind => self.texture_sampler_repeat,
                _ => self.texture_sampler,
            };
            variant.texture_set.replace(
                device,
                self.texture_layout,
                &util::texture_binding(texture.handle(), sampler),
            );
            std::mem::replace(&mut variant.texture, texture).destroy(device);
        }
    }

    pub fn update_camera(&mut self, frame: usize, uniform: &CameraUniform) {
        let bytes = bytemuck::bytes_of(uniform);
        self.camera_buffers[frame].write(bytes);
    }

    /// Vanilla `GuiEntityRenderer`: `info`, posed in GUI pixel space by its
    /// [`EntityRenderInfo::gui_pose`], drawn through `view_proj` and lit by
    /// `Lighting.Entry.ENTITY_IN_UI`. The caller clears and scissors the box.
    pub fn draw_in_gui(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        info: &EntityRenderInfo,
        view_proj: glam::Mat4,
        glint: [f32; 4],
    ) {
        let uniform = CameraUniform::with_view_proj(view_proj)
            .with_entity_in_ui_light()
            .with_glint(glint);
        self.gui_camera_buffers[frame].write(bytemuck::bytes_of(&uniform));
        let everywhere = [[0.0, 0.0, 0.0, 1.0]; 6];
        self.draw(
            pass,
            frame,
            std::slice::from_ref(info),
            &everywhere,
            glam::DVec3::ZERO,
            glam::DVec3::ZERO,
            f32::MAX,
            DrawTarget::Gui,
        );
    }

    pub fn update_player_skin(
        &mut self,
        device: &rhi::backend::Device,
        uuid: &uuid::Uuid,
        skin: &crate::player::skin::SkinData,
    ) {
        if !self.player_skins.contains_key(uuid) && self.player_skins.len() >= MAX_PLAYER_SKINS {
            tracing::warn!("Player skin cache full; keeping fallback texture for {uuid}");
            return;
        }

        let texture = util::create_sampled_texture(
            device,
            "player_skin_texture",
            &skin.pixels,
            skin.width,
            skin.height,
        );
        let set = util::create_texture_group(
            device,
            self.texture_layout,
            texture.handle(),
            self.texture_sampler,
        );

        if let Some(old) = self.player_skins.insert(
            uuid.to_owned(),
            PlayerSkinTexture {
                texture,
                set,
                slim: skin.slim,
            },
        ) {
            free_player_skin_texture(device, old);
        }

        tracing::debug!(
            "Player skin loaded for {uuid}: {}x{}",
            skin.width,
            skin.height
        );
    }

    pub fn remove_player_skin(&mut self, device: &rhi::backend::Device, uuid: &uuid::Uuid) {
        if let Some(skin) = self.player_skins.remove(uuid) {
            free_player_skin_texture(device, skin);
        }
    }

    pub fn clear_player_skins(&mut self, device: &rhi::backend::Device) {
        for (_, skin) in self.player_skins.drain() {
            free_player_skin_texture(device, skin);
        }
    }

    fn player_skin(&self, info: &EntityRenderInfo) -> Option<&PlayerSkinTexture> {
        if info.entity_kind != EntityKind::Player {
            return None;
        }
        self.player_skins.get(info.player_uuid.as_ref()?)
    }

    fn player_texture_set(
        &self,
        info: &EntityRenderInfo,
        fallback: rhi::backend::BindGroup,
    ) -> rhi::backend::BindGroup {
        self.player_skin(info).map_or(fallback, |skin| skin.set)
    }

    /// A player draws its fetched skin on a variant of that skin's model, or
    /// else `DefaultPlayerSkin.get(uuid)`'s variant.
    fn effective_variant_index(&self, info: &EntityRenderInfo) -> u32 {
        if info.entity_kind != EntityKind::Player {
            return info.variant_index;
        }
        let index = match (self.player_skin(info), info.player_uuid) {
            (Some(skin), _) if skin.slim => 0,
            (Some(_), _) => default_skin::SLIM_COUNT,
            (None, Some(uuid)) => default_skin::index(&uuid),
            (None, None) => default_skin::STEVE,
        };
        index as u32
    }

    /// Texture set and tint of each drawn equipment layer, in submit order.
    pub(crate) fn armor_layers<'a>(
        &'a self,
        armor: &'a ArmorRenderInfo,
        slot: usize,
    ) -> impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])> + 'a {
        self.equipment_layers(armor, move |asset| asset.layers_for(slot))
    }

    /// Vanilla `EquipmentLayerRenderer.renderLayers`: the asset's layers of
    /// one type, skipping those whose colour resolves to 0.
    fn equipment_layers<'a>(
        &'a self,
        equipment: &'a ArmorRenderInfo,
        layer_type: impl Fn(&'a ArmorAsset) -> &'a [ArmorTextureLayer] + 'a,
    ) -> impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])> + 'a {
        self.armor_assets
            .get(&*equipment.asset_id)
            .into_iter()
            .flat_map(layer_type)
            .filter_map(move |layer| {
                armor_layer_tint(layer, equipment).map(|tint| (layer.set, tint))
            })
    }

    fn collect_armor_draws(
        &self,
        vis: &[VisEntity<'_>],
        instances: &mut Instances,
    ) -> Vec<DrawRecord> {
        let mut records = Vec::new();
        for (vi, v) in vis.iter().enumerate() {
            // Equipment moves with the wearer's own animation.
            let worn = |model: &BakedEntityModel| self.compute_anim(v.entry.anim, model, v.info);
            if let Some(decor) = &v.info.llama_decor {
                let mesh = if v.info.is_baby {
                    &self.armor_meshes.baby_llama_decor
                } else {
                    &self.armor_meshes.llama_decor[decor.has_chest as usize]
                };
                let layers = self.equipment_layers(&decor.equipment, |asset| &asset.llama_body);
                self.push_equipment_draws(
                    vi,
                    v,
                    (&mesh.model, &mesh.vertex_buffer),
                    layers,
                    decor.equipment.foil,
                    worn,
                    instances,
                    &mut records,
                );
            }
            if let Some(harness) = &v.info.happy_ghast_harness {
                let mesh = &self.armor_meshes.happy_ghast_harness[v.info.is_baby as usize];
                let layers = self.equipment_layers(harness, |asset| &asset.happy_ghast_body);
                self.push_equipment_draws(
                    vi,
                    v,
                    (&mesh.model, &mesh.vertex_buffer),
                    layers,
                    harness.foil,
                    worn,
                    instances,
                    &mut records,
                );
            }
            if let Some(saddle) = v.info.saddle.as_ref().filter(|_| !v.info.is_baby) {
                let mesh = &self.armor_meshes.strider_saddle;
                let layers = self.equipment_layers(saddle, |asset| &asset.strider_saddle);
                self.push_equipment_draws(
                    vi,
                    v,
                    (&mesh.model, &mesh.vertex_buffer),
                    layers,
                    saddle.foil,
                    worn,
                    instances,
                    &mut records,
                );
            }
            for slot in ARMOR_SUBMIT_ORDER {
                let Some(armor) = &v.info.armor[slot] else {
                    continue;
                };
                let Some(mesh) =
                    self.armor_meshes
                        .for_entity(v.info.entity_kind, v.info.is_baby, slot)
                else {
                    continue;
                };
                let layers = self.armor_layers(armor, slot);
                self.push_equipment_draws(
                    vi,
                    v,
                    (&mesh.model, &mesh.vertex_buffer),
                    layers,
                    armor.foil,
                    worn,
                    instances,
                    &mut records,
                );
            }
            // Vanilla `WingsLayer`: the chest item's `wings` layers.
            if wears_wings(v.info.entity_kind)
                && let Some(chest) = &v.info.armor[CHEST_SLOT]
            {
                let mesh = &self.armor_meshes.elytra[v.info.is_baby as usize];
                let layers = self.equipment_layers(chest, |asset| &asset.wings);
                let anim = |model: &BakedEntityModel| {
                    entity_model::compute_elytra_anim(model, v.info.elytra_rot, v.info.is_crouching)
                };
                self.push_equipment_draws(
                    vi,
                    v,
                    (&mesh.model, &mesh.vertex_buffer),
                    layers,
                    chest.foil,
                    anim,
                    instances,
                    &mut records,
                );
            }
            if v.info.avatar.auto_spin_attack {
                let spin = &self.spin_attack;
                let anim = |model: &BakedEntityModel| {
                    entity_model::compute_spin_attack_anim(model, v.info.age_in_ticks)
                };
                let layer = std::iter::once((spin.texture_set, WHITE_TINT));
                let mesh = (&spin.model, &spin.vertex_buffer);
                self.push_equipment_draws(vi, v, mesh, layer, false, anim, instances, &mut records);
            }
        }
        records
    }

    /// One draw per part per equipment layer, posed by `anim`.
    // TODO: armor trims (`EquipmentLayerRenderer`) need a trim atlas; a foil
    // trimmed piece then glints over the trim too (`trimmedArmorGlint`).
    #[allow(clippy::too_many_arguments)]
    fn push_equipment_draws(
        &self,
        vi: usize,
        v: &VisEntity<'_>,
        (mesh, vertex_buffer): (&BakedEntityModel, &rhi::backend::Buffer),
        layers: impl Iterator<Item = (rhi::backend::BindGroup, [f32; 4])>,
        foil: bool,
        anim: impl FnOnce(&BakedEntityModel) -> entity_model::PartAnim,
        instances: &mut Instances,
        records: &mut Vec<DrawRecord>,
    ) {
        let mut layers = layers.peekable();
        if layers.peek().is_none() {
            return;
        }
        let part_transforms = mesh.compute_part_transforms(&anim(mesh));
        // `renderShaderGlint`: only the first layer drawn shines.
        for (index, (texture_set, tint)) in layers.enumerate() {
            let glint = if foil && index == 0 {
                ARMOR_GLINT
            } else {
                NO_ENTITY_GLINT
            };
            for (part, (start, part_count)) in mesh.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                let first_instance = instances.len() as u32;
                let model = v.entity_mat * part_transforms[part];
                instances.push(
                    vi,
                    EntityInstance {
                        model: model.to_cols_array_2d(),
                        tint,
                        // Vanilla equipment is `NO_OVERLAY`: no hurt/death red.
                        overlay_color: NO_OVERLAY,
                        uv_params: [0.0, 0.0, ARMOR_ALPHA_CUTOFF, v.info.light.lane()],
                        glint,
                    },
                );
                records.push(DrawRecord {
                    texture_set,
                    vertex_buffer: vertex_buffer.handle(),
                    part_start: *start,
                    part_count: *part_count,
                    first_instance,
                    instance_count: 1,
                });
            }
        }
    }

    fn compute_anim(
        &self,
        anim_type: AnimationType,
        model: &BakedEntityModel,
        info: &EntityRenderInfo,
    ) -> entity_model::PartAnim {
        let mut anim = self.compute_base_anim(anim_type, model, info);
        if info.entity_kind == EntityKind::Player {
            // `PlayerModel.setupAnim`: an overlay part is only visible when
            // its `PlayerModelPart` is shown.
            for overlay in &entity_model::PLAYER_OVERLAY_PARTS {
                if !overlay.part.shown_in(info.skin_parts)
                    && let Some(part) = model.parts.iter().position(|p| p.name == overlay.name)
                {
                    anim.scale.push((part, glam::Vec3::ZERO));
                }
            }
        }
        anim
    }

    fn compute_base_anim(
        &self,
        anim_type: AnimationType,
        model: &BakedEntityModel,
        info: &EntityRenderInfo,
    ) -> entity_model::PartAnim {
        // Vanilla `wrapDegrees(headRot - bodyRot)`; matters once a model
        // clamps it (equine +-20).
        let local_head_y = crate::entity::wrap_degrees(info.head_y_rot_deg - info.body_y_rot_deg);
        match anim_type {
            AnimationType::Quadruped => entity_model::compute_quadruped_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.head_y_offset,
                info.head_x_rot_deg_override,
            ),
            AnimationType::Chicken => entity_model::compute_chicken_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.flap,
                info.flap_speed,
            ),
            AnimationType::Humanoid => entity_model::compute_avatar_anim(
                model,
                WalkPose {
                    head_x_rot_deg: info.head_x_rot_deg,
                    head_y_rot_deg: local_head_y,
                    walk_pos: info.walk_anim_pos,
                    walk_speed: info.walk_anim_speed,
                    crouching: info.is_crouching,
                    passenger: info.is_passenger,
                },
                &AvatarPose {
                    swing: info.attack_time,
                    age: info.age_in_ticks,
                    fall_flying: info.fall_flying.is_some(),
                    speed_value: info.fall_flying.map_or(1.0, |glide| glide.speed_value),
                    ..info.avatar
                },
            ),
            AnimationType::Enderman => entity_model::compute_enderman_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                info.is_creepy,
                info.layer_block.is_some(),
            ),
            AnimationType::Zombie => entity_model::compute_zombie_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.aggressive,
                // `getMainHandItemStack() == ItemStack.EMPTY`.
                !info.is_baby || info.main_hand.is_none_or(|kind| kind == ItemKind::Air),
                info.age_in_ticks,
                info.attack_time,
            ),
            AnimationType::Skeleton => entity_model::compute_skeleton_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.aggressive,
                info.main_hand == Some(ItemKind::Bow),
                info.left_handed,
                info.age_in_ticks,
                info.attack_time,
            ),
            AnimationType::Spider => entity_model::compute_spider_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
            ),
            AnimationType::EndCrystal => entity_model::compute_end_crystal_anim(
                model,
                info.age_in_ticks,
                info.crystal_shows_bottom,
            ),
            AnimationType::Endermite => {
                entity_model::compute_endermite_anim(model, info.age_in_ticks)
            }
            AnimationType::Tadpole => {
                entity_model::compute_tadpole_anim(model, info.age_in_ticks, info.is_in_water)
            }
            AnimationType::Vex => entity_model::compute_vex_anim(
                model,
                &entity_model::VexState {
                    head_x_rot_deg: info.head_x_rot_deg,
                    local_head_y_rot_deg: local_head_y,
                    age_in_ticks: info.age_in_ticks,
                    is_charging: info.variant_index != 0,
                    item_in_right_hand: info.held_items[0].is_some(),
                    item_in_left_hand: info.held_items[1].is_some(),
                },
            ),
            AnimationType::Silverfish => {
                entity_model::compute_silverfish_anim(model, info.age_in_ticks)
            }
            AnimationType::Villager => entity_model::compute_villager_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_unhappy,
                info.age_in_ticks,
            ),
            AnimationType::Witch => entity_model::compute_witch_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                info.nose_wobble_speed,
                info.main_hand.is_some(),
            ),
            AnimationType::Wolf => entity_model::compute_wolf_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &entity_model::WolfAnimInputs {
                    is_sitting: info.is_sitting,
                    is_angry: info.is_angry,
                    is_baby: info.is_baby,
                    tail_angle: info.tail_angle,
                    head_roll_angle: info.head_roll_angle,
                    shake_anim: info.shake_anim,
                },
            ),
            AnimationType::Feline => entity_model::compute_feline_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &entity_model::FelineAnimInputs {
                    is_crouching: info.is_crouching,
                    is_sprinting: info.is_sprinting,
                    is_sitting: info.is_sitting,
                    lie_down_amount: info.lie_down_amount,
                    lie_down_amount_tail: info.lie_down_amount_tail,
                    relax_state_one_amount: info.relax_state_one_amount,
                    is_baby: info.is_baby,
                },
            ),
            AnimationType::Rabbit => entity_model::compute_rabbit_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.hop_elapsed_secs,
                info.is_baby,
            ),
            AnimationType::Equine => entity_model::compute_equine_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &entity_model::EquineAnimInputs {
                    kind: if !info.is_baby {
                        entity_model::EquineKind::Adult
                    } else if matches!(info.entity_kind, EntityKind::Donkey | EntityKind::Mule) {
                        entity_model::EquineKind::BabyDonkey
                    } else {
                        entity_model::EquineKind::BabyHorse
                    },
                    eat_anim: info.eat_anim,
                    stand_anim: info.stand_anim,
                    feeding_anim: info.feeding_anim,
                    animate_tail: info.animate_tail,
                },
            ),
            AnimationType::Squid => entity_model::compute_squid_anim(model, info.tentacle_angle),
            AnimationType::Bat => entity_model::compute_bat_anim(
                model,
                local_head_y,
                info.bat_elapsed_secs,
                info.bat_resting,
            ),
            AnimationType::Armadillo => entity_model::compute_armadillo_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_baby,
                &info.armadillo,
            ),
            AnimationType::Hoglin => entity_model::compute_hoglin_anim(
                model,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_baby,
                info.golem_attack_ticks as i32,
            ),
            AnimationType::Ravager => entity_model::compute_ravager_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.ravager,
            ),
            AnimationType::Goat => entity_model::compute_goat_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.is_baby,
                &info.goat,
            ),
            AnimationType::Wither => entity_model::compute_wither_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.body_y_rot_deg,
                info.age_in_ticks,
                &info.wither,
            ),
            AnimationType::Blaze => entity_model::compute_blaze_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.age_in_ticks,
            ),
            AnimationType::Ghast => {
                entity_model::compute_ghast_anim(model, info.age_in_ticks, &info.happy_ghast)
            }
            AnimationType::Piglin => entity_model::compute_piglin_anim(
                model,
                &entity_model::PiglinState {
                    head_x_rot_deg: info.head_x_rot_deg,
                    local_head_y_rot_deg: local_head_y,
                    walk_pos: info.walk_anim_pos,
                    walk_speed: info.walk_anim_speed,
                    speed_value: info.fall_flying.map_or(1.0, |glide| glide.speed_value),
                    is_fall_flying: info.fall_flying.is_some(),
                    age_in_ticks: info.age_in_ticks,
                    swing_animation: info.attack_time,
                    is_baby: info.is_baby,
                    is_crouching: info.is_crouching,
                    is_passenger: info.is_passenger,
                    has_main_hand_item: info.held_items[info.piglin.left_handed as usize].is_some(),
                    zombified_aggressive: (info.entity_kind == EntityKind::ZombifiedPiglin)
                        .then_some(info.aggressive),
                    piglin: info.piglin,
                },
            ),
            AnimationType::Phantom => entity_model::compute_phantom_anim(model, info.flap),
            AnimationType::Warden => entity_model::compute_warden_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.warden,
            ),
            AnimationType::Breeze => entity_model::compute_breeze_anim(model, &info.breeze),
            AnimationType::WindCharge => {
                entity_model::compute_wind_charge_anim(model, info.age_in_ticks)
            }
            AnimationType::Creaking => entity_model::compute_creaking_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.creaking,
            ),
            AnimationType::Guardian => entity_model::compute_guardian_anim(
                model,
                &entity_model::GuardianState {
                    head_x_rot_deg: info.head_x_rot_deg,
                    local_head_y_rot_deg: local_head_y,
                    age_in_ticks: info.age_in_ticks,
                    guardian: info.guardian,
                },
            ),
            AnimationType::Illager => entity_model::compute_illager_anim(
                model,
                &entity_model::IllagerState {
                    head_x_rot_deg: info.head_x_rot_deg,
                    local_head_y_rot_deg: local_head_y,
                    walk_pos: info.walk_anim_pos,
                    walk_speed: info.walk_anim_speed,
                    age_in_ticks: info.age_in_ticks,
                    swing_animation: info.attack_time,
                    is_riding: info.is_passenger,
                    has_main_hand_item: info.held_items[info.illager.left_handed as usize]
                        .is_some(),
                    illager: info.illager,
                },
            ),
            AnimationType::Strider => entity_model::compute_strider_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                info.is_ridden,
            ),
            AnimationType::EnderDragon => {
                entity_model::compute_ender_dragon_anim(model, &info.ender_dragon)
            }
            AnimationType::Axolotl => entity_model::compute_axolotl_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.age_in_ticks,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.axolotl,
            ),
            AnimationType::PolarBear => entity_model::compute_polar_bear_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.stand_anim,
                if info.is_baby { 0.5 } else { 1.0 },
            ),
            AnimationType::Fox => entity_model::compute_fox_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.fox,
            ),
            AnimationType::Panda => entity_model::compute_panda_anim(
                model,
                info.is_baby,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.panda,
            ),
            AnimationType::Bee => {
                entity_model::compute_bee_anim(model, info.age_in_ticks, &info.bee)
            }
            AnimationType::Parrot => entity_model::compute_parrot_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.parrot,
            ),
            AnimationType::Dolphin => entity_model::compute_dolphin_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.age_in_ticks,
                info.dolphin_moving,
            ),
            AnimationType::Turtle => entity_model::compute_turtle_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.turtle,
            ),
            AnimationType::Sniffer => entity_model::compute_sniffer_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.sniffer,
            ),
            AnimationType::Allay => entity_model::compute_allay_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.age_in_ticks,
                &info.allay,
            ),
            AnimationType::SnowGolem => {
                entity_model::compute_snow_golem_anim(model, info.head_x_rot_deg, local_head_y)
            }
            AnimationType::CopperGolem => entity_model::compute_copper_golem_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                &info.copper_golem,
            ),
            AnimationType::Fish => entity_model::compute_fish_anim(
                model,
                info.age_in_ticks,
                info.is_in_water,
                info.entity_kind == EntityKind::Pufferfish,
            ),
            AnimationType::Golem => entity_model::compute_golem_anim(
                model,
                info.head_x_rot_deg,
                local_head_y,
                info.walk_anim_pos,
                info.walk_anim_speed,
                info.golem_attack_ticks,
                info.golem_offer_flower_ticks,
            ),
            AnimationType::Boat => entity_model::compute_boat_anim(
                model,
                info.rowing_time_left,
                info.rowing_time_right,
            ),
            AnimationType::Arrow => entity_model::compute_arrow_anim(model, info.arrow_shake),
            AnimationType::EvokerFangs => {
                entity_model::compute_evoker_fangs_anim(model, info.bite_progress)
            }
            AnimationType::ArmorStand => {
                entity_model::compute_armor_stand_anim(model, &info.armor_stand)
            }
            AnimationType::MagmaCube => entity_model::compute_magma_cube_anim(model, info.squish),
            AnimationType::Static => entity_model::PartAnim::default(),
        }
    }

    /// The translation is anchor-relative, subtracted in f64 (see
    /// `Camera::anchor`).
    fn entity_matrix(info: &EntityRenderInfo, anchor: glam::DVec3) -> glam::Mat4 {
        let mut body_y_rot_deg = info.body_y_rot_deg;
        if info.is_converting {
            // Vanilla `setupRotations` isShaking: a per-tick body-yaw jitter.
            // The addend is a radians-magnitude value applied to degrees —
            // vanilla's own unit mixing, ported literally (~±1.26 degrees).
            // Applied here, after the head-vs-body split, so the head shakes
            // with the body like vanilla.
            body_y_rot_deg += (info.age_in_ticks.floor() * 3.25).cos() * std::f32::consts::PI * 0.4;
        }
        let translation = info.gui_pose.unwrap_or(glam::Mat4::IDENTITY)
            * glam::Mat4::from_translation((*info.position - anchor).as_vec3());
        // Vanilla `LivingEntityRenderer.submit`'s bed offset, then
        // `setupRotations`: death wins over the sleeping pose.
        // TODO: vanilla keys these on `Pose.SLEEPING`; pomme on SLEEPING_POS,
        // since the handler reduces the pose to crouching.
        let bed = info.sleeping_direction.filter(|_| info.is_sleeping);
        let mut base = translation;
        if let Some(direction) = bed {
            let head_offset = info.sleeping_eye_height - 0.1;
            let (step_x, step_z) = direction.step();
            base *= glam::Mat4::from_translation(glam::Vec3::new(
                -step_x * head_offset,
                0.0,
                -step_z * head_offset,
            ));
        }
        if !info.is_sleeping {
            base *= glam::Mat4::from_rotation_y((180.0 - body_y_rot_deg).to_radians());
        }
        if info.death_time > 0.0 {
            base *= glam::Mat4::from_rotation_z(
                death_fall_degrees(info.death_time, info.entity_kind).to_radians(),
            );
        } else if info.avatar.auto_spin_attack {
            base *= glam::Mat4::from_rotation_x((-90.0 - info.head_x_rot_deg).to_radians())
                * glam::Mat4::from_rotation_y((info.age_in_ticks * -75.0).to_radians());
        } else if info.is_sleeping {
            let angle = bed.map_or(body_y_rot_deg, BedDirection::render_yaw_deg);
            base *= glam::Mat4::from_rotation_y(angle.to_radians())
                * glam::Mat4::from_rotation_z(flip_degrees(info.entity_kind).to_radians())
                * glam::Mat4::from_rotation_y(270.0_f32.to_radians());
        }
        // `AvatarRenderer.setupRotations`: a gliding player leans into the
        // glide and turns toward where it moves.
        if let Some(glide) = info
            .fall_flying
            .filter(|_| info.entity_kind == EntityKind::Player)
        {
            if !info.avatar.auto_spin_attack {
                base *= glam::Mat4::from_rotation_x(
                    (glide.scale() * (-90.0 - info.head_x_rot_deg)).to_radians(),
                );
            }
            if let Some(y_rot) = glide.y_rot {
                base *= glam::Mat4::from_rotation_y(y_rot);
            }
        } else if info.entity_kind == EntityKind::Player && info.avatar.swim_amount > 0.0 {
            let target = if info.avatar.in_water {
                -90.0 - info.head_x_rot_deg
            } else {
                -90.0
            };
            base *= glam::Mat4::from_rotation_x((info.avatar.swim_amount * target).to_radians());
            if info.avatar.visually_swimming {
                base *= glam::Mat4::from_translation(glam::Vec3::new(0.0, -1.0, 0.3));
            }
        }
        // body_transform sits before the parts (whose root transforms carry
        // the convention's X flip), matching vanilla's setupRotations order.
        let base = info.body_transform.map_or(base, |m| base * m);
        // AvatarRenderer applies its fixed player scale after setupRotations
        // and before the model's -1.501 Y translation. Pomme's part transforms
        // own that rebase, so the scale belongs immediately before the parts
        // here.
        if info.entity_kind == EntityKind::Player {
            base * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE))
        } else {
            base
        }
    }

    /// Where the right and left arms' items of `info` go relative to
    /// `anchor`, and the display each takes.
    pub fn held_item_placements(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> [Option<(DisplayContext, glam::Mat4)>; 2] {
        let mut placements = [None; 2];
        if let Some(pose) = self.carried_item_pose(info, anchor) {
            placements[usize::from(info.left_handed)] = Some((DisplayContext::Ground, pose));
            return placements;
        }
        let Some(hands) = self.hand_poses(info, anchor) else {
            return placements;
        };
        for (arm, pose) in hands.into_iter().enumerate() {
            placements[arm] = Some((DisplayContext::hand(false, arm == 0), pose));
        }
        if let Some((arm, pose)) = self.held_to_eye_pose(info, anchor) {
            placements[arm] = Some((DisplayContext::Head, pose));
        }
        placements
    }

    /// The layers that draw only the main hand item, on the ground display:
    /// `CrossedArmsItemLayer`, `WitchItemLayer`, `FoxHeldItemLayer`,
    /// `PandaHoldsItemLayer` and `DolphinCarryingItemLayer`.
    fn carried_item_pose(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<glam::Mat4> {
        use glam::{Mat4, Vec3};
        let rot_x = Mat4::from_rotation_x;
        let rot_z = Mat4::from_rotation_z;
        let translate = |x: f32, y: f32, z: f32| Mat4::from_translation(Vec3::new(x, y, z));
        let root = || Self::model_frame(info, anchor);
        match info.entity_kind {
            EntityKind::Witch if info.main_hand == Some(ItemKind::Potion) => {
                let [nose] = self.part_frames(info, anchor, ["nose"])?;
                Some(
                    nose * translate(0.0625, 0.25, 0.0)
                        * rot_z(PI)
                        * rot_x(140.0f32.to_radians())
                        * rot_z(10.0f32.to_radians())
                        * rot_x(PI),
                )
            }
            EntityKind::Witch | EntityKind::Villager | EntityKind::WanderingTrader => {
                let [arms] = self.part_frames(info, anchor, ["arms"])?;
                Some(
                    arms * rot_x(0.75)
                        * Mat4::from_scale(Vec3::splat(1.07))
                        * translate(0.0, 0.13, -0.34)
                        * rot_x(PI),
                )
            }
            EntityKind::Fox => {
                let [head] = self.part_frames(info, anchor, ["head"])?;
                // The head's posed position, without its rotation.
                let at = (root().inverse() * head).w_axis.truncate();
                let scale = if info.is_baby { 0.75 } else { 1.0 };
                let yaw = crate::entity::wrap_degrees(info.head_y_rot_deg - info.body_y_rot_deg);
                let offset = match (info.is_baby, info.fox.is_sleeping) {
                    (true, true) => Vec3::new(0.4, 0.26, 0.15),
                    (true, false) => Vec3::new(0.06, 0.26, -0.5),
                    (false, true) => Vec3::new(0.46, 0.26, 0.22),
                    (false, false) => Vec3::new(0.06, 0.27, -0.5),
                };
                let lie = if info.fox.is_sleeping {
                    rot_z(FRAC_PI_2)
                } else {
                    Mat4::IDENTITY
                };
                Some(
                    root()
                        * Mat4::from_translation(at)
                        * Mat4::from_scale(Vec3::splat(scale))
                        * rot_z(info.fox.head_roll_angle)
                        * Mat4::from_rotation_y(yaw.to_radians())
                        * rot_x(info.head_x_rot_deg.to_radians())
                        * Mat4::from_translation(offset)
                        * rot_x(FRAC_PI_2)
                        * lie,
                )
            }
            EntityKind::Panda if info.panda.is_sitting && !info.panda.is_scared => {
                let (chew, back) = if info.panda.is_eating {
                    let chew = (info.age_in_ticks * 0.6).sin();
                    (chew, 0.2 * chew + 0.2)
                } else {
                    (0.0, 0.0)
                };
                Some(root() * translate(0.1, 1.4 - 0.09 * chew, -0.6 - back))
            }
            EntityKind::Dolphin => {
                let tilt = info.head_x_rot_deg.abs() / 60.0;
                let (up, forward) = if info.head_x_rot_deg < 0.0 {
                    (-0.5, 0.5)
                } else {
                    (0.8, 0.2)
                };
                Some(root() * translate(0.0, 1.0 + tilt * up, -1.0 + tilt * forward))
            }
            _ => None,
        }
    }

    /// `LivingEntityRenderer.submit`'s model frame, which layers start in.
    fn model_frame(info: &EntityRenderInfo, anchor: glam::DVec3) -> glam::Mat4 {
        Self::entity_matrix(info, anchor)
            * glam::Mat4::from_scale(glam::Vec3::new(-1.0, -1.0, 1.0))
            * glam::Mat4::from_translation(glam::Vec3::new(0.0, -1.501, 0.0))
    }

    /// Vanilla `ItemInHandLayer.submitArmWithItem` up to the item's display
    /// transform: the right then left hand, relative to `anchor`, for the
    /// kinds whose renderer has the layer. Their arm pose stays `EMPTY` while
    /// holding an item.
    pub fn hand_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<[glam::Mat4; 2]> {
        // The vindicator's, evoker's and illusioner's `ItemInHandLayer`s
        // draw only while fighting or casting.
        let casting = info.illager.arm_pose == entity_model::IllagerArmPose::Spellcasting;
        let shown = match info.entity_kind {
            EntityKind::Vindicator => info.aggressive,
            EntityKind::Evoker => casting,
            EntityKind::Illusioner => casting || info.aggressive,
            _ => true,
        };
        if !shown {
            return None;
        }
        if !matches!(
            info.entity_kind,
            EntityKind::Player
                | EntityKind::Zombie
                | EntityKind::Husk
                | EntityKind::Drowned
                | EntityKind::ZombieVillager
                | EntityKind::Skeleton
                | EntityKind::Stray
                | EntityKind::Bogged
                | EntityKind::WitherSkeleton
                | EntityKind::Piglin
                | EntityKind::PiglinBrute
                | EntityKind::ZombifiedPiglin
                | EntityKind::Giant
                | EntityKind::Pillager
                | EntityKind::Vindicator
                | EntityKind::Evoker
                | EntityKind::Illusioner
                | EntityKind::ArmorStand
                | EntityKind::Vex
                | EntityKind::Allay
                | EntityKind::CopperGolem
        ) {
            return None;
        }
        // These two's `translateToHand` isn't just the arm part.
        match info.entity_kind {
            EntityKind::Allay => return self.allay_hand_poses(info, anchor),
            EntityKind::CopperGolem => return self.copper_golem_hand_poses(info, anchor),
            _ => {}
        }
        let [right, left] = self.part_frames(info, anchor, ["right_arm", "left_arm"])?;
        // `ItemInHandLayer.useBabyOffset`: never for an armor stand.
        let baby_offset = info.is_baby && info.entity_kind != EntityKind::ArmorStand;
        let to_hand = |right_arm: bool| {
            if info.entity_kind == EntityKind::Vex {
                entity_model::vex_hand_transform(right_arm)
            } else {
                glam::Mat4::IDENTITY
            }
        };
        // `ItemInHandLayer`'s spear steps, which only a player's pose takes.
        let spear = |right_arm: bool| {
            if info.entity_kind != EntityKind::Player {
                return glam::Mat4::IDENTITY;
            }
            let pose = &info.avatar;
            let stab = if pose.swing_arm == Some((right_arm, SwingAnimationType::Stab)) {
                entity_model::third_person_attack_item(pose.main_spear, info.attack_time)
            } else {
                glam::Mat4::IDENTITY
            };
            let charge = pose
                .using
                .filter(|using| {
                    using.right_arm == right_arm
                        && pose.arm_poses[usize::from(!right_arm)] == ArmPose::Spear
                })
                .and_then(|using| {
                    Some(entity_model::third_person_use_item(
                        using.spear?,
                        using.ticks,
                        info.attack_time,
                        pose.ticks_since_hit,
                        right_arm,
                    ))
                })
                .unwrap_or(glam::Mat4::IDENTITY);
            stab * charge
        };
        Some([
            right * to_hand(true) * held_item::arm_to_item(true, baby_offset) * spear(true),
            left * to_hand(false) * held_item::arm_to_item(false, baby_offset) * spear(false),
        ])
    }

    /// `AllayModel.translateToHand`, which puts both arms' items together.
    fn allay_hand_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<[glam::Mat4; 2]> {
        use glam::{Mat4, Vec3};
        let [body] = self.part_frames(info, anchor, ["body"])?;
        let arm_x =
            entity_model::allay_arm_x_rot(info.walk_anim_speed, info.allay.holding_progress);
        let hand = body
            * Mat4::from_translation(Vec3::new(0.0, 0.0625, 0.1875))
            * Mat4::from_rotation_x(arm_x)
            * Mat4::from_scale(Vec3::splat(0.7))
            * Mat4::from_translation(Vec3::new(0.0625, 0.0, 0.0));
        Some([true, false].map(|right| hand * held_item::arm_to_item(right, false)))
    }

    /// `CopperGolemModel.translateToHand`.
    fn copper_golem_hand_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<[glam::Mat4; 2]> {
        use glam::{Mat4, Vec3};
        let [right, left] = self.part_frames(info, anchor, ["right_arm", "left_arm"])?;
        let grip = |right_arm: bool| {
            let grip = if info.copper_golem.is_idle {
                let turn = if right_arm { -FRAC_PI_2 } else { FRAC_PI_2 };
                Mat4::from_rotation_y(turn) * Mat4::from_translation(Vec3::new(0.0, 0.0, 0.125))
            } else {
                Mat4::from_scale(Vec3::splat(0.55))
                    * Mat4::from_translation(Vec3::new(-0.125, 0.3125, -0.1875))
            };
            grip * held_item::arm_to_item(right_arm, false)
        };
        Some([right * grip(true), left * grip(false)])
    }

    /// Vanilla `PlayerItemInHandLayer.renderItemHeldToEye`: the arm holding a
    /// spyglass up, and where it goes instead of the hand.
    fn held_to_eye_pose(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> Option<(usize, glam::Mat4)> {
        let using = info.avatar.using.filter(|using| {
            info.entity_kind == EntityKind::Player
                && info.avatar.arm_poses[usize::from(!using.right_arm)] == ArmPose::Spyglass
                && info.attack_time < 1.0e-5
        })?;
        let [head] = self.part_frames_with(info, anchor, ["head"], |model, anim| {
            let Some(head) = model.parts.iter().position(|p| p.name == "head") else {
                return;
            };
            for (_, rot) in anim.rotation.iter_mut().filter(|(part, _)| *part == head) {
                rot.x = rot.x.clamp(-FRAC_PI_6, FRAC_PI_2);
            }
        })?;
        let side = if using.right_arm { 2.5 } else { -2.5 };
        // `CustomHeadLayer.translateToHead`, then out to the eye.
        let to_eye = glam::Mat4::from_translation(glam::Vec3::new(0.0, -0.25, 0.0))
            * glam::Mat4::from_rotation_y(PI)
            * glam::Mat4::from_scale(glam::Vec3::new(0.625, -0.625, -0.625))
            * glam::Mat4::from_translation(glam::Vec3::new(side / 16.0, -0.0625, 0.0));
        Some((usize::from(!using.right_arm), head * to_eye))
    }

    /// `ModelPart.translateAndRotate` for each of `names`, posed as `info`
    /// draws: where a layer attached to that part starts, relative to
    /// `anchor`, in vanilla's frame.
    fn part_frames<const N: usize>(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
        names: [&str; N],
    ) -> Option<[glam::Mat4; N]> {
        self.part_frames_with(info, anchor, names, |_, _| {})
    }

    /// [`Self::part_frames`] with the layer's own change to the pose.
    fn part_frames_with<const N: usize>(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
        names: [&str; N],
        adjust: impl FnOnce(&BakedEntityModel, &mut PartAnim),
    ) -> Option<[glam::Mat4; N]> {
        let entry = self.mobs.get(&info.entity_kind)?;
        let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
        let mut anim = self.compute_anim(entry.anim, &variant.model, info);
        // `ArmorStandModel.translateToHand` shows a hidden arm for the item.
        if info.entity_kind == EntityKind::ArmorStand {
            anim.scale.retain(|&(_, scale)| scale != glam::Vec3::ZERO);
        }
        // `SkeletonModel.translateToHand` moves each thin arm a pixel in, and
        // `PlayerModel.translateToHand` a slim one half a pixel.
        let nudge = match info.entity_kind {
            _ if matches!(entry.anim, AnimationType::Skeleton) => Some(1.0),
            EntityKind::Player
                if (self.effective_variant_index(info) as usize) < default_skin::SLIM_COUNT =>
            {
                Some(0.5)
            }
            _ => None,
        };
        if let Some(nudge) = nudge {
            for (name, x) in [("right_arm", nudge), ("left_arm", -nudge)] {
                let Some(part) = variant.model.parts.iter().position(|p| p.name == name) else {
                    continue;
                };
                let shift = glam::Vec3::new(x, 0.0, 0.0);
                match anim.translation.iter_mut().find(|(i, _)| *i == part) {
                    Some((_, moved)) => *moved += shift,
                    None => anim.translation.push((part, shift)),
                }
            }
        }
        adjust(&variant.model, &mut anim);
        let parts = variant.model.compute_part_transforms(&anim);
        let entity = Self::entity_matrix(info, anchor);
        // Part frames are vanilla's with Y negated (the bake negates it), so
        // the layer's steps go through the mirror back to vanilla's frame.
        let y_mirror = glam::Mat4::from_scale(glam::Vec3::new(1.0, -1.0, 1.0));
        let mut frames = [glam::Mat4::IDENTITY; N];
        for (frame, name) in frames.iter_mut().zip(names) {
            let part = variant.model.parts.iter().position(|p| p.name == name)?;
            *frame = entity * parts[part] * y_mirror;
        }
        Some(frames)
    }

    /// Vanilla's block layers (`CarriedBlockLayer`, `MushroomCowMushroomLayer`,
    /// `SnowGolemHeadLayer`): where each of `info`'s layer blocks sits, at the
    /// block's corner relative to `anchor`, and the overlay it takes.
    // TODO: an invisible glowing mooshroom's or snow golem's block as an
    // outline only (`submitOnlyOutline`); the item pipeline outlines only
    // what it draws.
    pub fn block_layer_poses(
        &self,
        info: &EntityRenderInfo,
        anchor: glam::DVec3,
    ) -> (Vec<glam::Mat4>, [f32; 4]) {
        use glam::{Mat4, Vec3};
        let rot_y = |degrees: f32| Mat4::from_rotation_y(degrees.to_radians());
        let root = || Self::model_frame(info, anchor);
        // The mushroom and pumpkin layers' last steps onto the block's corner.
        let to_corner =
            |scale: Vec3| Mat4::from_scale(scale) * Mat4::from_translation(Vec3::splat(-0.5));
        let mushroom = to_corner(Vec3::new(-1.0, -1.0, 1.0));
        let shown = info.visibility == Visibility::Visible;
        let poses = match info.entity_kind {
            EntityKind::Enderman => vec![
                root()
                    * Mat4::from_translation(Vec3::new(0.0, 0.6875, -0.75))
                    * Mat4::from_rotation_x(20.0f32.to_radians())
                    * rot_y(45.0)
                    * Mat4::from_translation(Vec3::new(0.25, 0.1875, 0.25))
                    * Mat4::from_scale(Vec3::new(-0.5, -0.5, 0.5))
                    * rot_y(90.0),
            ],
            EntityKind::Mooshroom if !info.is_baby && shown => {
                let body = root() * Mat4::from_translation(Vec3::new(0.2, -0.35, 0.5));
                let head = self.part_frames(info, anchor, ["head"]);
                [
                    Some(body * rot_y(-48.0) * mushroom),
                    Some(
                        body * rot_y(42.0)
                            * Mat4::from_translation(Vec3::new(0.1, 0.0, -0.6))
                            * rot_y(-48.0)
                            * mushroom,
                    ),
                    head.map(|[head]| {
                        head * Mat4::from_translation(Vec3::new(0.0, -0.7, -0.2))
                            * rot_y(-78.0)
                            * mushroom
                    }),
                ]
                .into_iter()
                .flatten()
                .collect()
            }
            EntityKind::SnowGolem if shown => self
                .part_frames(info, anchor, ["head"])
                .map(|[head]| {
                    head * Mat4::from_translation(Vec3::new(0.0, -0.34375, 0.0))
                        * rot_y(180.0)
                        * to_corner(Vec3::new(0.625, -0.625, -0.625))
                })
                .into_iter()
                .collect(),
            _ => Vec::new(),
        };
        // `getOverlayCoords(state, 0)`; the carried block takes none.
        let overlay = if info.entity_kind == EntityKind::Enderman {
            NO_OVERLAY
        } else {
            overlay_color(info, 0.0)
        };
        (poses, overlay)
    }

    /// Draws `entities` for the camera, or into a shader pack's shadow maps
    /// with `shadow`, which leaves the camera's outlines alone.
    #[allow(clippy::too_many_arguments)]
    pub fn draw(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        entities: &[EntityRenderInfo],
        frustum: &[[f32; 4]; 6],
        anchor: glam::DVec3,
        eye: glam::DVec3,
        cull_dist: f32,
        target: DrawTarget,
    ) {
        if target == DrawTarget::Camera {
            self.outline_records = Default::default();
            self.pack_layers = Default::default();
        }
        if entities.is_empty() {
            return;
        }

        // Build the per-frame instance buffer + draw records on the CPU
        // (immutable reads of self.mobs), grouped by variant so each (variant,
        // part) becomes a single instanced draw. `vis`/`groups` borrow
        // self.mobs and are dropped at the end of this block, before the buffer
        // write below.
        let mut instances = Instances::default();
        let (opaque, armor, culled, translucent, body, wind, eyes, swirl, water_mask, outline) = {
            let mut vis: Vec<VisEntity> = Vec::new();
            for info in entities {
                let Some(entry) = self.mobs.get(&info.entity_kind) else {
                    continue;
                };
                let drawn = match target {
                    DrawTarget::Shadow(casters) => casters.casts(info.pack_shadow),
                    DrawTarget::Camera => info.pack_shadow != PackShadow::FirstPersonPlayer,
                    DrawTarget::Gui => true,
                };
                if !drawn || !info.skip_cull && !entity_visible(info, frustum, eye, cull_dist) {
                    continue;
                }
                let variant = entry.base_variant(info.is_baby, self.effective_variant_index(info));
                let entity_mat = Self::entity_matrix(info, anchor);
                let anim = self.compute_anim(entry.anim, &variant.model, info);
                // Shared with every overlay that isn't `own_pivots`.
                let part_transforms = variant.model.compute_part_transforms(&anim);
                vis.push(VisEntity {
                    info,
                    entry,
                    entity_mat,
                    anim,
                    part_transforms,
                });
            }
            if vis.is_empty() {
                return;
            }

            // Opaque pass: base model + opaque overlays (sheep wool, villager
            // clothing). Overlay layers are exactly coplanar with the base and
            // rely on LessOrEqual depth + draw order to win, so emit in layer
            // phases (all bases, then slot 0 across all entities, then slot
            // 1, ...) — interleaving per entity would let a shared group
            // created by an earlier entity draw a later entity's lower layer
            // after its upper one.
            let mut opaque = VariantGroups::default();
            let mut culled = VariantGroups::default();
            let mut translucent = VariantGroups::default();
            // An invisible glowing mob's parts that only leave their outline.
            let mut outline_only = VariantGroups::default();
            // Translucent bodies, drawn after their translucent layers.
            let mut translucent_bodies = Vec::new();
            // Wind bodies (a wind charge), drawn with the breeze's wind layers.
            let mut wind_bodies = Vec::new();
            for (vi, v) in vis.iter().enumerate() {
                let base = v
                    .entry
                    .base_variant(v.info.is_baby, self.effective_variant_index(v.info));
                let texture_set = self.player_texture_set(v.info, base.texture_set);
                let overlay = overlay_color(v.info, v.info.white_overlay_progress);
                let member = (vi, v.info.base_tint, overlay, [0.0, 0.0]);
                match body_route(v.info) {
                    Route::Draw if base.overlay_kind == OverlayKind::OpaqueCulled => {
                        culled.add(base, texture_set, member);
                    }
                    Route::Draw if base.overlay_kind == OverlayKind::BodyTranslucent => {
                        translucent_bodies.push((base, texture_set, member));
                    }
                    Route::Draw if base.overlay_kind == OverlayKind::BreezeWind => {
                        let uv = wind_offset(v.info.entity_kind, v.info.age_in_ticks);
                        wind_bodies.push((base, texture_set, (vi, member.1, NO_OVERLAY, uv)));
                    }
                    Route::Draw => opaque.add(base, texture_set, member),
                    Route::Translucent => {
                        let [r, g, b, a] = v.info.base_tint;
                        translucent.add(
                            base,
                            texture_set,
                            (vi, [r, g, b, a * SEEN_ALPHA], member.2, member.3),
                        );
                    }
                    Route::OutlineOnly => outline_only.add(base, texture_set, member),
                    Route::Skip => {}
                }
            }
            for slot in 0..MAX_OVERLAYS {
                for (vi, v) in vis.iter().enumerate() {
                    if slot >= v.entry.overlays(v.info.is_baby).len() {
                        continue;
                    }
                    let overlay = v.entry.overlay_variant(
                        v.info.is_baby,
                        slot,
                        v.info.overlay_variants[slot],
                    );
                    let group = match overlay.overlay_kind {
                        OverlayKind::Opaque => &mut opaque,
                        OverlayKind::OpaqueCulled => &mut culled,
                        _ => continue,
                    };
                    if let Some(tint) = v.info.overlay_tints[slot] {
                        let member = (vi, tint, overlay_color(v.info, 0.0), [0.0, 0.0]);
                        add_layer(v.info, overlay, member, group, &mut outline_only);
                    }
                }
            }

            let mut body = collect_overlays(&vis, OverlayKind::BodyTranslucent, &mut outline_only);
            for (base, texture_set, member) in translucent_bodies {
                body.add(base, texture_set, member);
            }
            let mut wind = collect_overlays(&vis, OverlayKind::BreezeWind, &mut outline_only);
            for (base, texture_set, member) in wind_bodies {
                wind.add(base, texture_set, member);
            }
            let eyes = collect_overlays(&vis, OverlayKind::EyesTranslucent, &mut outline_only);
            let swirl = collect_overlays(&vis, OverlayKind::SwirlAdditive, &mut outline_only);
            let water_mask = collect_overlays(&vis, OverlayKind::WaterMask, &mut outline_only);

            // Vanilla's EMISSIVE eyes and swirl skip the lightmap; Iris lights
            // the swirl through `gbuffers_entities`.
            let opaque = opaque.emit(&vis, &mut instances, false);
            let armor = self.collect_armor_draws(&vis, &mut instances);
            let culled = culled.emit(&vis, &mut instances, false);
            let translucent = translucent.emit(&vis, &mut instances, false);
            let body = body.emit(&vis, &mut instances, false);
            let wind = wind.emit(&vis, &mut instances, false);
            let eyes = eyes.emit(&vis, &mut instances, true);
            let swirl = swirl.emit(&vis, &mut instances, self.pack_binding.is_none());
            let water_mask = water_mask.emit(&vis, &mut instances, false);
            let outline_only = outline_only.emit(&vis, &mut instances, false);
            // Eyes and the energy swirl don't affect the outline; vanilla's
            // outline-only parts use the unculled `RenderTypes.outline`.
            let outline = [
                outline_records(
                    &[&opaque, &armor, &body, &outline_only],
                    &vis,
                    &mut instances,
                ),
                outline_records(&[&culled, &translucent], &vis, &mut instances),
            ];
            (
                opaque,
                armor,
                culled,
                translucent,
                body,
                wind,
                eyes,
                swirl,
                water_mask,
                outline,
            )
        };

        // Write the instance buffer (clamped to capacity; the cap is far above
        // any realistic entity count, so overflow only drops the tail with a
        // warning).
        let count = instances.len().min(MAX_INSTANCES);
        if instances.len() > MAX_INSTANCES {
            tracing::warn!(
                "Entity instances ({}) exceed cap {}, dropping excess",
                instances.len(),
                MAX_INSTANCES
            );
        }
        let bytes = bytemuck::cast_slice(&instances.data[..count]);
        let buffer = match target {
            DrawTarget::Shadow(_) => &mut self.shadow_instance_buffers[frame],
            DrawTarget::Gui => &mut self.gui_instance_buffers[frame],
            DrawTarget::Camera => {
                self.instance_count = count;
                self.outline_records = outline;
                // TODO: under a shader pack, through its translucent entity
                // program.
                self.water_mask_records = if self.pack_binding.is_none() {
                    water_mask
                } else {
                    Vec::new()
                };
                &mut self.instance_buffers[frame]
            }
        };
        buffer.write(bytes);
        let buffer = buffer.handle();
        let camera = if target == DrawTarget::Gui {
            self.gui_camera_sets[frame]
        } else {
            self.camera_sets[frame]
        };

        let pack_pipeline = self.pack_binding.map(|pack| pack.pipeline);
        for (layer, pipeline, records) in [
            (None, self.pipeline, opaque),
            (None, self.pipeline, armor),
            (None, self.culled_pipeline, culled),
            (
                Some(PackLayer::TranslucentCulled),
                self.translucent_culled_pipeline,
                translucent,
            ),
            (
                Some(PackLayer::Translucent),
                self.body_translucent_pipeline,
                body,
            ),
            (
                Some(PackLayer::Translucent),
                self.body_translucent_pipeline,
                wind,
            ),
            (Some(PackLayer::Eyes), self.eyes_pipeline, eyes),
            (Some(PackLayer::Swirl), self.swirl_pipeline, swirl),
        ] {
            match layer {
                Some(layer) if pack_pipeline.is_some() && target == DrawTarget::Camera => {
                    self.pack_layers[layer as usize].extend(records);
                }
                _ => {
                    let pipeline = pack_pipeline.unwrap_or(pipeline);
                    self.record_pass(pass, camera, buffer, pipeline, &records, count);
                }
            }
        }
    }

    /// The last `draw`'s boat water patches, which vanilla's
    /// `FeatureRenderDispatcher.executeTranslucent` draws last, just before
    /// translucent terrain.
    pub fn draw_water_masks(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let buffer = self.instance_buffers[frame].handle();
        self.record_pass(
            pass,
            self.camera_sets[frame],
            buffer,
            self.water_mask_pipeline,
            &self.water_mask_records,
            self.instance_count,
        );
    }

    /// Whether the last `draw` kept any of `layer` for a pack pass.
    pub fn has_pack_layer(&self, layer: PackLayer) -> bool {
        !self.pack_layers[layer as usize].is_empty()
    }

    /// Draws, and drops, the last `draw`'s `layer` through the bound pack
    /// program.
    pub fn draw_pack_layer(
        &mut self,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        layer: PackLayer,
    ) {
        let Some(pack) = self.pack_binding else {
            return;
        };
        let pipeline = match layer {
            PackLayer::TranslucentCulled | PackLayer::Swirl => {
                pack.variant.unwrap_or(pack.pipeline)
            }
            PackLayer::Translucent | PackLayer::Eyes => pack.pipeline,
        };
        let buffer = self.instance_buffers[frame].handle();
        let records = std::mem::take(&mut self.pack_layers[layer as usize]);
        self.record_pass(
            pass,
            self.camera_sets[frame],
            buffer,
            pipeline,
            &records,
            self.instance_count,
        );
    }

    /// Whether the last `draw` left any glowing outline to draw.
    pub fn has_outlines(&self) -> bool {
        self.outline_records
            .iter()
            .any(|records| !records.is_empty())
    }

    /// The last `draw`'s glowing outlines, into the outline target's pass.
    pub fn draw_outlines(&self, pass: &mut rhi::backend::RenderPassEncoder, frame: usize) {
        let buffer = self.instance_buffers[frame].handle();
        for (pipeline, records) in self.outline_pipelines.iter().zip(&self.outline_records) {
            self.record_pass(
                pass,
                self.camera_sets[frame],
                buffer,
                *pipeline,
                records,
                self.instance_count,
            );
        }
    }

    fn record_pass(
        &self,
        pass: &mut rhi::backend::RenderPassEncoder,
        camera: rhi::backend::BindGroup,
        instances: rhi::backend::BufferHandle,
        pipeline: rhi::backend::RenderPipeline,
        records: &[DrawRecord],
        count: usize,
    ) {
        if records.is_empty() {
            return;
        }
        pass.set_pipeline(&pipeline);
        // Per-instance data (binding 1) is the same buffer for the whole pass;
        // gl_InstanceIndex (incl. firstInstance) indexes into it.
        pass.set_vertex_buffer(1, instances);
        let mut last_vb = rhi::backend::BufferHandle::default();
        let mut last_texture_set = rhi::backend::BindGroup::default();
        for r in records {
            if r.first_instance as usize + r.instance_count as usize > count {
                continue; // dropped by the capacity clamp above
            }
            if r.vertex_buffer != last_vb || r.texture_set != last_texture_set {
                match &self.pack_binding {
                    Some(pack) => {
                        pass.set_bind_groups(0, &pack.sets);
                        pass.set_bind_group(3, r.texture_set);
                    }
                    None => pass.set_bind_groups(0, &[camera, r.texture_set, self.lightmap_set]),
                }
                pass.set_vertex_buffer(0, r.vertex_buffer);
                last_vb = r.vertex_buffer;
                last_texture_set = r.texture_set;
            }
            pass.draw(
                r.part_count,
                r.instance_count,
                r.part_start,
                r.first_instance,
            );
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.destroy_pipelines(device);
        [
            self.translucent_culled_pipeline,
            self.pipeline,
            self.culled_pipeline,
            self.body_translucent_pipeline,
            self.eyes_pipeline,
            self.swirl_pipeline,
            self.water_mask_pipeline,
        ] = create_pipelines(device, targets, self.pipeline_layout);
    }

    fn destroy_pipelines(&self, device: &rhi::backend::Device) {
        for pipeline in [
            self.translucent_culled_pipeline,
            self.pipeline,
            self.culled_pipeline,
            self.body_translucent_pipeline,
            self.eyes_pipeline,
            self.swirl_pipeline,
            self.water_mask_pipeline,
        ] {
            pipeline.destroy(device);
        }
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        destroy_armor_assets(device, &mut self.armor_assets);

        util::destroy_buffers(device, &mut self.camera_buffers);
        util::destroy_buffers(device, &mut self.instance_buffers);
        util::destroy_buffers(device, &mut self.shadow_instance_buffers);
        util::destroy_buffers(device, &mut self.gui_camera_buffers);
        util::destroy_buffers(device, &mut self.gui_instance_buffers);
        util::destroy_bind_groups(device, self.gui_camera_sets.drain(..));

        for mesh in self
            .armor_meshes
            .humanoid
            .iter_mut()
            .chain(self.armor_meshes.husk.iter_mut())
            .chain(self.armor_meshes.wither_skeleton.iter_mut())
            .chain(self.armor_meshes.zombie_villager.iter_mut())
            .chain(self.armor_meshes.piglin.iter_mut())
            .chain(self.armor_meshes.armor_stand.iter_mut())
            .chain(self.armor_meshes.small_armor_stand.iter_mut())
            .chain(self.armor_meshes.llama_decor.iter_mut())
            .chain([&mut self.armor_meshes.baby_llama_decor])
            .chain(self.armor_meshes.happy_ghast_harness.iter_mut())
            .chain([&mut self.armor_meshes.strider_saddle])
            .chain(self.armor_meshes.elytra.iter_mut())
        {
            std::mem::take(&mut mesh.vertex_buffer).destroy(device);
        }

        self.texture_sampler.destroy(device);
        self.texture_sampler_repeat.destroy(device);

        let variants = self
            .mobs
            .values_mut()
            .flat_map(|entry| {
                entry
                    .adult_variants
                    .iter_mut()
                    .chain(entry.baby_variants.iter_mut().flatten())
                    .chain(entry.adult_overlays.iter_mut().flatten())
                    .chain(entry.baby_overlays.iter_mut().flatten())
            })
            .chain([&mut self.spin_attack]);
        for v in variants {
            std::mem::take(&mut v.vertex_buffer).destroy(device);
            std::mem::take(&mut v.texture).destroy(device);
            v.texture_set.destroy(device);
        }
        for (_, skin) in self.player_skins.drain() {
            free_player_skin_texture(device, skin);
        }

        self.destroy_pipelines(device);
        for pipeline in self.outline_pipelines {
            pipeline.destroy(device);
        }
        self.pipeline_layout.destroy(device);
        util::destroy_bind_groups(device, self.camera_sets.drain(..));
        self.camera_layout.destroy(device);
        self.texture_layout.destroy(device);
    }
}

/// The entity layers a shader pack draws after the opaque ones, each in its
/// own pass through its program (Iris's `IrisPipelines`), in draw order.
#[derive(Clone, Copy)]
pub enum PackLayer {
    /// `entityTranslucentCull`: an invisible mob the viewer sees.
    TranslucentCulled,
    /// `entityTranslucent`.
    Translucent,
    Eyes,
    Swirl,
}

impl PackLayer {
    pub const ALL: [Self; 4] = [
        Self::TranslucentCulled,
        Self::Translucent,
        Self::Eyes,
        Self::Swirl,
    ];

    pub fn geometry(self) -> PackGeometry {
        match self {
            Self::TranslucentCulled | Self::Translucent => PackGeometry::EntitiesTranslucent,
            Self::Eyes => PackGeometry::EntityEyes,
            Self::Swirl => PackGeometry::Entities,
        }
    }
}

/// A culled, drawable entity with its world transform, animation, and the
/// base model's per-part matrices precomputed.
struct VisEntity<'a> {
    info: &'a EntityRenderInfo,
    entry: &'a MobEntry,
    entity_mat: glam::Mat4,
    anim: entity_model::PartAnim,
    part_transforms: Vec<glam::Mat4>,
}

/// One instanced (variant, part) draw: a run of `instance_count` instances from
/// `first_instance` in the per-frame instance buffer.
#[derive(Clone, Copy)]
struct DrawRecord {
    texture_set: rhi::backend::BindGroup,
    vertex_buffer: rhi::backend::BufferHandle,
    part_start: u32,
    part_count: u32,
    first_instance: u32,
    instance_count: u32,
}

/// The frame's instances, each with the visible entity it belongs to.
#[derive(Default)]
struct Instances {
    data: Vec<EntityInstance>,
    owners: Vec<usize>,
}

impl Instances {
    fn push(&mut self, owner: usize, instance: EntityInstance) {
        self.data.push(instance);
        self.owners.push(owner);
    }

    fn len(&self) -> usize {
        self.data.len()
    }
}

/// Copies of `records`' instances whose entity glows, recoloured to its
/// outline colour: vanilla resubmits every outline-affecting render type as
/// its `outline()` type.
fn outline_records(
    records: &[&[DrawRecord]],
    vis: &[VisEntity],
    instances: &mut Instances,
) -> Vec<DrawRecord> {
    let mut outline = Vec::new();
    for record in records.iter().copied().flatten() {
        let first_instance = instances.len() as u32;
        for i in record.first_instance..record.first_instance + record.instance_count {
            let owner = instances.owners[i as usize];
            if let Some(color) = vis[owner].info.outline_color {
                let instance = EntityInstance {
                    tint: rgb_tint(color),
                    ..instances.data[i as usize]
                };
                instances.push(owner, instance);
            }
        }
        let instance_count = instances.len() as u32 - first_instance;
        if instance_count > 0 {
            outline.push(DrawRecord {
                first_instance,
                instance_count,
                ..*record
            });
        }
    }
    outline
}

/// (visible-entity index, tint, overlay color, uv scroll) for one instance.
type Member = (usize, [f32; 4], [f32; 4], [f32; 2]);

/// Visible entities grouped by variant (geometry), so each variant's parts emit
/// one instanced draw covering all its entities.
#[derive(Default)]
struct VariantGroups<'a> {
    groups: Vec<(&'a MobVariant, rhi::backend::BindGroup, Vec<Member>)>,
}

impl<'a> VariantGroups<'a> {
    fn add(
        &mut self,
        variant: &'a MobVariant,
        texture_set: rhi::backend::BindGroup,
        member: Member,
    ) {
        let key = variant as *const MobVariant as usize;
        let gi =
            match self.groups.iter().position(|(v, set, _)| {
                *v as *const MobVariant as usize == key && *set == texture_set
            }) {
                Some(gi) => gi,
                None => {
                    self.groups.push((variant, texture_set, Vec::new()));
                    self.groups.len() - 1
                }
            };
        self.groups[gi].2.push(member);
    }

    /// The groups' draws; `unlit` ones skip the lightmap.
    fn emit(&self, vis: &[VisEntity], instances: &mut Instances, unlit: bool) -> Vec<DrawRecord> {
        let mut records = Vec::new();
        for (variant, texture_set, members) in &self.groups {
            let cutoff = match variant.overlay_kind {
                OverlayKind::BreezeWind | OverlayKind::BodyTranslucent => TRANSLUCENT_ALPHA_CUTOFF,
                _ => ENTITY_ALPHA_CUTOFF,
            };
            let lane_flags = if variant.overlay_kind == OverlayKind::BreezeWind {
                NO_CARDINAL_LIGHTING
            } else {
                0.0
            };
            let own: Option<Vec<Vec<glam::Mat4>>> = variant.own_pivots.then(|| {
                members
                    .iter()
                    .map(|(vi, ..)| variant.model.compute_part_transforms(&vis[*vi].anim))
                    .collect()
            });
            for (p, (start, part_count)) in variant.model.part_ranges.iter().enumerate() {
                if *part_count == 0 {
                    continue;
                }
                let first_instance = instances.len() as u32;
                for (k, (vi, tint, overlay, uv)) in members.iter().enumerate() {
                    let part = match &own {
                        Some(own) => own[k][p],
                        None => vis[*vi].part_transforms[p],
                    };
                    let model = vis[*vi].entity_mat * part;
                    let light = if unlit {
                        UNLIT_LANE
                    } else {
                        vis[*vi].info.light.lane() + lane_flags
                    };
                    instances.push(
                        *vi,
                        EntityInstance {
                            model: model.to_cols_array_2d(),
                            tint: *tint,
                            overlay_color: *overlay,
                            uv_params: [uv[0], uv[1], cutoff, light],
                            glint: if vis[*vi].info.foil {
                                SOLID_ENTITY_GLINT
                            } else {
                                NO_ENTITY_GLINT
                            },
                        },
                    );
                }
                records.push(DrawRecord {
                    texture_set: *texture_set,
                    vertex_buffer: variant.vertex_buffer.handle(),
                    part_start: *start,
                    part_count: *part_count,
                    first_instance,
                    instance_count: members.len() as u32,
                });
            }
        }
        records
    }
}

/// Group the non-opaque overlays of one kind (body / eyes / swirl) by variant.
/// Where vanilla sends a part of an entity's model.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Route {
    Draw,
    /// The `entityTranslucentCull` body of an invisible mob the viewer sees.
    Translucent,
    /// Only into the outline, for an invisible glowing mob.
    OutlineOnly,
    Skip,
}

/// `LivingEntityRenderer.getRenderType` for the base model.
fn body_route(info: &EntityRenderInfo) -> Route {
    match info.visibility {
        Visibility::Visible => Route::Draw,
        Visibility::Seen => Route::Translucent,
        Visibility::Hidden if info.outline_color.is_some() => Route::OutlineOnly,
        Visibility::Hidden => Route::Skip,
    }
}

/// A layer of an invisible mob: most hide (`RenderLayer.
/// coloredCutoutModelCopyLayerRender`), eyes, the energy swirl and the breeze's
/// wind ignore it,
/// and sheep wool and the slime shell leave their outline.
fn layer_route(info: &EntityRenderInfo, kind: OverlayKind, invisible_outline: bool) -> Route {
    if info.visibility == Visibility::Visible
        || matches!(
            kind,
            OverlayKind::EyesTranslucent | OverlayKind::SwirlAdditive | OverlayKind::BreezeWind
        )
    {
        Route::Draw
    } else if invisible_outline && info.outline_color.is_some() {
        Route::OutlineOnly
    } else {
        Route::Skip
    }
}

/// Adds `layer` to `group`, or only to `outline_only`, as `layer_route`
/// sends it.
fn add_layer<'a>(
    info: &EntityRenderInfo,
    layer: &'a MobVariant,
    member: Member,
    group: &mut VariantGroups<'a>,
    outline_only: &mut VariantGroups<'a>,
) {
    match layer_route(info, layer.overlay_kind, layer.invisible_outline) {
        Route::OutlineOnly => outline_only.add(layer, layer.texture_set, member),
        Route::Skip => {}
        _ => group.add(layer, layer.texture_set, member),
    }
}

fn collect_overlays<'a>(
    vis: &[VisEntity<'a>],
    kind: OverlayKind,
    outline_only: &mut VariantGroups<'a>,
) -> VariantGroups<'a> {
    let mut groups = VariantGroups::default();
    for (vi, v) in vis.iter().enumerate() {
        let uv = match kind {
            OverlayKind::SwirlAdditive => swirl_offset(v.info.entity_kind, v.info.age_in_ticks),
            OverlayKind::BreezeWind => wind_offset(v.info.entity_kind, v.info.age_in_ticks),
            _ => [0.0, 0.0],
        };
        // The body layer flashes red with the entity (vanilla passes the hurt
        // overlay coords); the emissive eyes/swirl layers never do.
        let overlay_color = if kind == OverlayKind::BodyTranslucent {
            overlay_color(v.info, 0.0)
        } else {
            NO_OVERLAY
        };
        for slot in 0..v.entry.overlays(v.info.is_baby).len() {
            let overlay =
                v.entry
                    .overlay_variant(v.info.is_baby, slot, v.info.overlay_variants[slot]);
            if overlay.overlay_kind != kind {
                continue;
            }
            if let Some(tint) = v.info.overlay_tints[slot] {
                let member = (vi, tint, overlay_color, uv);
                add_layer(v.info, overlay, member, &mut groups, outline_only);
            }
        }
    }
    groups
}

/// Vanilla `EnergySwirlLayer`'s UV scroll: each layer's `xOffset(t) % 1`,
/// and `t * 0.01 % 1`.
fn swirl_offset(kind: EntityKind, t: f32) -> [f32; 2] {
    let x = match kind {
        EntityKind::Wither => (t * 0.02).cos() * 3.0,
        _ => t * 0.01,
    };
    [x % 1.0, t * 0.01 % 1.0]
}

/// `BreezeWindLayer.xOffset` and `WindChargeRenderer.xOffset`: the wind's U
/// scroll, `t * 0.02 % 1` and `t * 0.03 % 1`.
fn wind_offset(kind: EntityKind, t: f32) -> [f32; 2] {
    let rate = match kind {
        EntityKind::WindCharge | EntityKind::BreezeWindCharge => 0.03,
        _ => 0.02,
    };
    [t * rate % 1.0, 0.0]
}

/// `LivingEntityRenderer.getOverlayCoords` read from `OverlayTexture`: the
/// hurt row's red, else the white row at `white_overlay_progress`, which only
/// the base model passes; its layers pass 0.
fn overlay_color(info: &EntityRenderInfo, white_overlay_progress: f32) -> [f32; 4] {
    if info.has_red_overlay {
        HURT_OVERLAY
    } else {
        white_overlay(white_overlay_progress)
    }
}

/// `OverlayTexture`'s white row at `u(progress)`: how much of the base colour
/// survives the white.
pub(crate) fn white_overlay(progress: f32) -> [f32; 4] {
    let u = (progress * 15.0) as i32;
    let survives = ((1.0 - u as f32 / 15.0 * 0.75) * 255.0) as i32;
    [1.0, 1.0, 1.0, survives as f32 / 255.0]
}

const ANIM_MARGIN: f32 = 0.5;
/// Vanilla `AvatarRenderer.scale`: players render at 15/16 model scale.
const PLAYER_MODEL_SCALE: f32 = 0.9375;

/// Standing eye height, which positions a sleeper on its bed and a
/// spectator's camera on the entity it spectates.
pub(crate) fn standing_eye_height(kind: EntityKind, is_baby: bool) -> f32 {
    match kind {
        _ if is_baby => dimensions::EntityDimensions::baby_eye_height(kind),
        _ => dimensions::EntityDimensions::eye_height(kind),
    }
}

/// Vanilla (width, height) hitbox per supported mob, scaled for babies; used to
/// build the cull bounding sphere.
pub(crate) fn entity_bounds(kind: EntityKind, is_baby: bool) -> (f32, f32) {
    let (w, h) = match kind {
        EntityKind::Pig => (0.9, 0.9),
        EntityKind::Cow => (0.9, 1.4),
        EntityKind::Chicken => (0.4, 0.7),
        EntityKind::Sheep => (0.9, 1.3),
        EntityKind::Zombie
        | EntityKind::Husk
        | EntityKind::Drowned
        | EntityKind::ZombieVillager
        | EntityKind::Villager
        | EntityKind::Witch => (0.6, 1.95),
        EntityKind::Skeleton | EntityKind::Stray | EntityKind::Bogged => (0.6, 1.99),
        EntityKind::WitherSkeleton => (0.7, 2.4),
        EntityKind::Creeper => (0.6, 1.7),
        EntityKind::Spider => (1.4, 0.9),
        EntityKind::Silverfish => (0.4, 0.3),
        EntityKind::Enderman => (0.6, 2.9),
        EntityKind::Slime => (0.52, 0.52),
        EntityKind::Wolf => (0.6, 0.85),
        EntityKind::Cat | EntityKind::Ocelot => (0.6, 0.7),
        EntityKind::Rabbit => (0.49, 0.6),
        EntityKind::Horse
        | EntityKind::Mule
        | EntityKind::SkeletonHorse
        | EntityKind::ZombieHorse => (1.3964844, 1.6),
        EntityKind::Donkey => (1.3964844, 1.5),
        EntityKind::Squid | EntityKind::GlowSquid => (0.8, 0.8),
        EntityKind::Bat => (0.5, 0.9),
        EntityKind::Sniffer => (1.9, 1.75),
        EntityKind::Cod => (0.5, 0.3),
        // Salmon/pufferfish scale with their variant; use the largest.
        EntityKind::Salmon => (1.05, 0.6),
        EntityKind::TropicalFish => (0.5, 0.4),
        EntityKind::Pufferfish => (0.7, 0.7),
        EntityKind::IronGolem => (1.4, 2.7),
        EntityKind::Player => (0.6, 1.8),
        _ => {
            let d = dimensions::EntityDimensions::of(kind);
            (d.width, d.height)
        }
    };
    if is_baby {
        let baby = dimensions::EntityDimensions::scalable(w, h).baby(kind);
        (baby.width, baby.height)
    } else {
        (w, h)
    }
}

/// Bounding-sphere frustum + distance cull. The frustum planes operate on
/// camera-relative coords (like chunk cull), so the entity position is
/// rebased against the eye in f64 first.
fn entity_visible(
    info: &EntityRenderInfo,
    frustum: &[[f32; 4]; 6],
    eye: glam::DVec3,
    cull_dist: f32,
) -> bool {
    let (w, mut h) = entity_bounds(info.entity_kind, info.is_baby);
    // A standing polar bear's hitbox stretches up to double height.
    if info.entity_kind == EntityKind::PolarBear {
        h *= 1.0 + info.stand_anim;
    }
    // Renderer `getBoundingBoxForCulling().inflate(..)` overrides grow the
    // box on every side around the same center (the sniffer's head reaches
    // well past its hitbox).
    let inflate = match info.entity_kind {
        EntityKind::Sniffer => 0.6,
        _ => 0.0,
    };
    // `HappyGhastRenderer.getBoundingBoxForCulling` drops the box's floor by
    // half its height.
    let drop = if info.entity_kind == EntityKind::HappyGhast {
        h * 0.5
    } else {
        0.0
    };
    let (cw, ch) = (w + 2.0 * inflate, h + drop + 2.0 * inflate);
    // A body transform (slime size/squish) can grow the entity well past its
    // base bounds: scale the sphere and its center by the largest axis scale,
    // and pad the radius by the translation (pure-rotation transforms still
    // displace pivots — squid pitch, cat lie-down).
    let (scale, shift) = info.body_transform.map_or((1.0, 0.0), |m| {
        let s = m
            .x_axis
            .length_squared()
            .max(m.y_axis.length_squared())
            .max(m.z_axis.length_squared())
            .sqrt()
            .max(1.0);
        (s, m.w_axis.truncate().length())
    });
    let radius = (0.5 * (2.0 * cw * cw + ch * ch).sqrt() + ANIM_MARGIN) * scale + shift;
    let mut q = (*info.position - eye).as_vec3();
    q.y += (h - drop) * 0.5 * scale;
    // Distance-cull with the radius as margin so an oversized entity stays
    // visible while any of its body is in range.
    let max_dist = cull_dist + radius;
    if q.length_squared() > max_dist * max_dist {
        return false;
    }
    for pl in frustum {
        if pl[0] * q.x + pl[1] * q.y + pl[2] * q.z + pl[3] < -radius {
            return false;
        }
    }
    true
}

/// Anim part-name indices are computed against the base variant's model and
/// reused for each overlay draw, so overlay part order must match the base
/// (asserted at construction rather than rendering wrong limbs). Overlays
/// whose part poses also match share the base's transforms; the rest are
/// flagged `own_pivots` and get their own.
fn link_overlays(base: &[MobVariant], overlays: &mut [Vec<MobVariant>]) {
    let Some(base_first) = base.first() else {
        return;
    };
    let base_names: Vec<&str> = base_first
        .model
        .parts
        .iter()
        .map(|p| p.name.as_str())
        .collect();
    for overlay in overlays.iter_mut().flatten() {
        let overlay_names: Vec<&str> = overlay
            .model
            .parts
            .iter()
            .map(|p| p.name.as_str())
            .collect();
        assert_eq!(
            base_names, overlay_names,
            "overlay part order must match base; anim indices are shared across both"
        );
        overlay.own_pivots = !base_first.model.same_part_poses(&overlay.model);
    }
}

// TODO: share one vertex buffer + model per distinct mesh across texture
// variants (a zombie villager's 33 texture variants clone 2 meshes), and
// batch the per-texture one-time upload submits into one fence wait.
#[allow(clippy::too_many_arguments)]
fn build_variants(
    device: &rhi::backend::Device,
    texture_layout: rhi::backend::BindGroupLayout,
    texture_sampler: rhi::backend::Sampler,
    texture_sampler_repeat: rhi::backend::Sampler,
    resources: &dyn ResourceManager,
    variant: VariantDef,
) -> Vec<MobVariant> {
    let VariantDef {
        model,
        tex_variants,
        tex_size,
        overlay_kind,
        invisible_outline,
    } = variant;
    // The scrolling layers need REPEAT wrapping; everything else clamps.
    let sampler = match overlay_kind {
        OverlayKind::SwirlAdditive | OverlayKind::BreezeWind => texture_sampler_repeat,
        _ => texture_sampler,
    };
    let vert_bytes = bytemuck::cast_slice::<EntityVertex, u8>(&model.vertices);

    tex_variants
        .iter()
        .map(|tex_keys| {
            let vertex_buffer = rhi::backend::Buffer::with_data(
                device,
                "entity_vertices",
                vert_bytes,
                rhi::BufferUsages::VERTEX,
            );

            let texture = load_entity_texture(device, resources, tex_keys, tex_size);

            let texture_set =
                util::create_texture_group(device, texture_layout, texture.handle(), sampler);

            MobVariant {
                texture_keys: tex_keys,
                fallback_size: tex_size,
                model: model.clone(),
                vertex_buffer,
                texture,
                texture_set,
                overlay_kind,
                invisible_outline,
                own_pivots: false,
            }
        })
        .collect()
}

pub(super) fn load_entity_texture(
    device: &rhi::backend::Device,
    resources: &dyn ResourceManager,
    asset_keys: &[ResourceId],
    fallback_size: u32,
) -> rhi::backend::Texture {
    let (pixels, width, height) = asset_keys
        .iter()
        .find_map(|key| util::load_asset_png(resources, key))
        .unwrap_or_else(|| {
            tracing::warn!(
                "Failed to load entity texture {:?}, using fallback",
                asset_keys
            );
            fallback_texture(fallback_size)
        });

    util::create_sampled_texture(device, "entity_texture", &pixels, width, height)
}

// TODO: frames in flight may still read a replaced, removed or cleared skin;
// free it once they finish.
fn free_player_skin_texture(device: &rhi::backend::Device, skin: PlayerSkinTexture) {
    skin.texture.destroy(device);
    skin.set.destroy(device);
}

pub(super) fn fallback_texture(size: u32) -> (Vec<u8>, u32, u32) {
    let pixels = [219u8, 148, 148, 255].repeat((size * size) as usize);
    (pixels, size, size)
}

/// The entity render pipelines, in draw order: opaque base, translucent eyes,
/// additive swirl.
fn create_pipelines(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
) -> [rhi::backend::RenderPipeline; 7] {
    [
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::TranslucentCulled,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Opaque,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::OpaqueCulled,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::TranslucentDepthWrite,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Translucent,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::Additive,
            ModelInput::Instanced,
        ),
        create_pipeline(
            device,
            targets,
            layout,
            BlendMode::WaterMask,
            ModelInput::Instanced,
        ),
    ]
}

/// Binding 0: per-vertex mesh data. Instanced pipelines add binding 1 with
/// per-instance data (model columns + tint + overlay + uv), one EntityInstance
/// per (entity, part); push-constant ones bind only the mesh.
pub(crate) const INSTANCED_BUFFERS: [rhi::VertexBufferLayout<'static>; 2] = [
    EntityVertex::BUFFER,
    rhi::VertexBufferLayout {
        stride: size_of::<EntityInstance>() as u32,
        step_mode: rhi::VertexStepMode::Instance,
        attributes: &rhi::packed_attributes(3, [VertexFormat::Float32x4; 8]),
    },
];

/// Vanilla's `OUTLINE_NO_CULL` / `OUTLINE_CULL`: the instanced model drawn flat
/// in its outline colour into the outline target, with no depth or blend.
fn create_outline_pipeline(
    device: &rhi::backend::Device,
    layout: rhi::backend::PipelineLayout,
    cull_mode: rhi::CullMode,
) -> rhi::backend::RenderPipeline {
    rhi::backend::create_render_pipeline(
        device,
        super::entity_outline::targets(),
        layout,
        &rhi::RenderPipelineDesc {
            cull_mode,
            ..rhi::RenderPipelineDesc::new(
                "entity outline",
                shader::include_shader!("entity.vert"),
                shader::include_shader!("entity_outline.frag"),
                &INSTANCED_BUFFERS,
            )
        },
    )
}

/// Source of a draw's model matrix: mobs are GPU-instanced (binding 1, a perf
/// divergence from vanilla); block entities keep vanilla's per-draw
/// push-constant transform (binding 0 only).
pub(super) enum ModelInput {
    Instanced,
    PushConstant,
}

/// The energy swirl's glow.
// TODO: vanilla `ENERGY_SWIRL` is `BlendFunction.ADDITIVE`, one and one.
pub(crate) const SWIRL_BLEND: rhi::BlendState = rhi::BlendState {
    color: rhi::BlendComponent {
        src: rhi::BlendFactor::SrcAlpha,
        dst: rhi::BlendFactor::One,
    },
    alpha: rhi::BlendComponent {
        src: rhi::BlendFactor::One,
        dst: rhi::BlendFactor::One,
    },
};

pub(super) fn create_pipeline(
    device: &rhi::backend::Device,
    targets: rhi::backend::PipelineTargets,
    layout: rhi::backend::PipelineLayout,
    blend: BlendMode,
    model_input: ModelInput,
) -> rhi::backend::RenderPipeline {
    let vertex_shader: rhi::Shader = match model_input {
        ModelInput::Instanced => shader::include_shader!("entity.vert"),
        ModelInput::PushConstant => shader::include_shader!("block_entity.vert"),
    };
    let vertex_buffers = match model_input {
        ModelInput::Instanced => &INSTANCED_BUFFERS[..],
        ModelInput::PushConstant => &INSTANCED_BUFFERS[..1],
    };
    rhi::backend::create_render_pipeline(
        device,
        targets,
        layout,
        &rhi::RenderPipelineDesc {
            write_color: blend != BlendMode::WaterMask,
            cull_mode: if matches!(
                blend,
                BlendMode::OpaqueCulled | BlendMode::TranslucentCulled | BlendMode::WaterMask
            ) {
                rhi::CullMode::Back
            } else {
                rhi::CullMode::None
            },
            // Only the translucent eyes overlay skips depth-write (vanilla
            // `EYES`); the opaque base, slime shell, and additive swirl write
            // depth.
            depth: Some(if blend == BlendMode::Translucent {
                rhi::DepthState::READ_ONLY
            } else {
                rhi::DepthState::WRITE
            }),
            blend: match blend {
                BlendMode::Opaque | BlendMode::OpaqueCulled | BlendMode::WaterMask => None,
                // Glowing eyes, slime shell.
                BlendMode::Translucent
                | BlendMode::TranslucentDepthWrite
                | BlendMode::TranslucentCulled => Some(rhi::BlendState::TRANSLUCENT),
                BlendMode::Additive => Some(SWIRL_BLEND),
            },
            ..rhi::RenderPipelineDesc::new(
                "entity",
                vertex_shader,
                shader::include_shader!("entity.frag"),
                vertex_buffers,
            )
        },
    )
}

#[cfg(test)]
mod tests {
    use pomme_item::ItemStack;
    use pomme_item::components::{DyedColor, EquipmentSlot, Equippable};
    use pomme_registry::builtin::ItemKind;

    use super::{
        ArmorDye, EquipmentClientInfoJson, OverlayKind, Route, Visibility, armor_layer_defs,
        armor_render_info, body_route, layer_route,
    };

    /// `LlamaDecorLayer` takes any equippable asset, whatever its slot.
    #[test]
    fn equipment_render_info_ignores_the_equippable_slot() {
        let carpet = ItemStack::new(ItemKind::LightBlueCarpet, 1);
        let info = super::equipment_render_info(&carpet).expect("carpets have an asset");
        assert_eq!(&*info.asset_id, "minecraft:light_blue_carpet");
        let helmet = ItemStack::new(ItemKind::DiamondHelmet, 1);
        assert_eq!(
            &*super::equipment_render_info(&helmet).unwrap().asset_id,
            "minecraft:diamond"
        );
        assert!(super::equipment_render_info(&ItemStack::new(ItemKind::Stone, 1)).is_none());
    }

    /// The trader llama's decor resolves through its `llama_body` layer
    /// like a carpet's.
    #[test]
    fn llama_body_layers_resolve_their_own_texture_dir() {
        let info: EquipmentClientInfoJson = serde_json::from_str(
            r#"{"layers":{"llama_body":[{"texture":"minecraft:trader_llama"}]}}"#,
        )
        .expect("valid equipment fixture");
        let layers = armor_layer_defs(&info.layers["llama_body"], "llama_body");
        assert_eq!(
            layers[0].texture_key,
            crate::resources::resource_id!(
                "minecraft:textures/entity/equipment/llama_body/trader_llama.png"
            )
        );
        assert_eq!(layers[0].dye, ArmorDye::None);
    }

    fn invisible(visibility: Visibility, glowing: bool) -> EntityRenderInfo {
        EntityRenderInfo {
            visibility,
            outline_color: glowing.then_some(0xFFFFFF),
            ..Default::default()
        }
    }

    #[test]
    fn invisible_bodies_route_like_get_render_type() {
        assert_eq!(
            body_route(&invisible(Visibility::Visible, false)),
            Route::Draw
        );
        assert_eq!(
            body_route(&invisible(Visibility::Seen, true)),
            Route::Translucent
        );
        assert_eq!(
            body_route(&invisible(Visibility::Hidden, true)),
            Route::OutlineOnly
        );
        assert_eq!(
            body_route(&invisible(Visibility::Hidden, false)),
            Route::Skip
        );
    }

    #[test]
    fn invisible_layers_hide_but_eyes_stay_and_wool_outlines() {
        let hidden = invisible(Visibility::Hidden, true);
        let seen = invisible(Visibility::Seen, false);
        assert_eq!(
            layer_route(&hidden, OverlayKind::Opaque, false),
            Route::Skip
        );
        assert_eq!(layer_route(&seen, OverlayKind::Opaque, false), Route::Skip);
        assert_eq!(
            layer_route(&hidden, OverlayKind::EyesTranslucent, false),
            Route::Draw
        );
        assert_eq!(
            layer_route(&hidden, OverlayKind::SwirlAdditive, false),
            Route::Draw
        );
        assert_eq!(
            layer_route(&hidden, OverlayKind::Opaque, true),
            Route::OutlineOnly
        );
        assert_eq!(
            layer_route(&seen, OverlayKind::BodyTranslucent, true),
            Route::Skip
        );
        assert_eq!(
            layer_route(
                &invisible(Visibility::Visible, false),
                OverlayKind::Opaque,
                false
            ),
            Route::Draw
        );
    }

    #[test]
    fn armor_render_info_uses_equippable_slot_asset_and_dye() {
        let diamond = ItemStack::new(ItemKind::DiamondHelmet, 1);
        let diamond_info = armor_render_info(Some(&diamond), EquipmentSlot::Head)
            .expect("diamond helmet should expose its default equippable asset");
        assert_eq!(&*diamond_info.asset_id, "minecraft:diamond");
        assert_eq!(diamond_info.dyed_color, None);
        assert!(armor_render_info(Some(&diamond), EquipmentSlot::Chest).is_none());

        let leather =
            ItemStack::new(ItemKind::LeatherChestplate, 1).with(&DyedColor { rgb: 0x12_34_56 });
        let leather_info = armor_render_info(Some(&leather), EquipmentSlot::Chest)
            .expect("leather chestplate should expose its default equippable asset");
        assert_eq!(&*leather_info.asset_id, "minecraft:leather");
        assert_eq!(leather_info.dyed_color, Some(0x12_34_56));
    }

    #[test]
    fn armor_render_info_respects_explicit_equippable_removal() {
        let stripped = ItemStack::new(ItemKind::DiamondHelmet, 1).without::<Equippable>();
        assert!(armor_render_info(Some(&stripped), EquipmentSlot::Head).is_none());
    }

    #[test]
    fn equipment_layers_preserve_order_dye_defaults_and_resource_ids() {
        let info: EquipmentClientInfoJson = serde_json::from_str(
            r#"{
                "layers": {
                    "humanoid": [
                        {"texture":"minecraft:leather","dyeable":{"color_when_undyed":10511680}},
                        {"texture":"example:overlay"}
                    ]
                }
            }"#,
        )
        .expect("valid equipment fixture");
        let layers = armor_layer_defs(&info.layers["humanoid"], "humanoid");
        assert_eq!(layers.len(), 2);
        assert_eq!(
            layers[0].texture_key,
            crate::resources::resource_id!(
                "minecraft:textures/entity/equipment/humanoid/leather.png"
            )
        );
        assert_eq!(
            layers[0].dye,
            ArmorDye::Dyeable {
                color_when_undyed: Some(0xA0_65_40)
            }
        );
        assert_eq!(
            layers[1].texture_key,
            crate::resources::resource_id!(
                "example:textures/entity/equipment/humanoid/overlay.png"
            )
        );
        assert_eq!(layers[1].dye, ArmorDye::None);
    }

    use pomme_registry::builtin::EntityKind;

    use super::{EntityRenderInfo, EntityRenderer, FallFlyingPose, PLAYER_MODEL_SCALE};

    #[test]
    fn the_overlay_reads_the_hurt_row_then_the_white_row() {
        let info = |hurt| EntityRenderInfo {
            has_red_overlay: hurt,
            ..EntityRenderInfo::default()
        };
        // No white overlay leaves the base colour whole.
        assert_eq!(
            super::overlay_color(&info(false), 0.0),
            [1.0, 1.0, 1.0, 1.0]
        );
        // `OverlayTexture`'s u 15: a quarter of the base colour survives.
        assert_eq!(
            super::overlay_color(&info(false), 1.0),
            [1.0, 1.0, 1.0, 63.0 / 255.0]
        );
        // The hurt row is red whatever the white overlay's progress.
        assert_eq!(super::overlay_color(&info(true), 1.0), super::HURT_OVERLAY);
    }

    #[test]
    fn player_matrix_applies_vanilla_avatar_scale() {
        let player = EntityRenderInfo {
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let player_matrix = EntityRenderer::entity_matrix(&player, glam::DVec3::ZERO);
        assert!((player_matrix.x_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
        assert!((player_matrix.y_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);
        assert!((player_matrix.z_axis.truncate().length() - PLAYER_MODEL_SCALE).abs() < 1e-6);

        let zombie = EntityRenderInfo {
            entity_kind: EntityKind::Zombie,
            ..Default::default()
        };
        let zombie_matrix = EntityRenderer::entity_matrix(&zombie, glam::DVec3::ZERO);
        assert!((zombie_matrix.x_axis.truncate().length() - 1.0).abs() < 1e-6);
    }

    #[test]
    fn sleeping_player_matrix_uses_bed_facing_and_standing_eye_offset() {
        use crate::entity::components::Position;
        use crate::world::block::BedDirection;

        let cases = [
            BedDirection::North,
            BedDirection::South,
            BedDirection::West,
            BedDirection::East,
        ];
        for direction in cases {
            let info = EntityRenderInfo {
                position: Position::new(10.0, 64.6875, -4.5),
                is_sleeping: true,
                sleeping_direction: Some(direction),
                sleeping_eye_height: 1.62,
                entity_kind: EntityKind::Player,
                ..Default::default()
            };
            let matrix = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
            let (step_x, step_z) = direction.step();
            let translation = matrix.w_axis.truncate();
            let expected_translation =
                glam::Vec3::new(10.0 - step_x * 1.52, 64.6875, -4.5 - step_z * 1.52);
            assert!(
                translation.abs_diff_eq(expected_translation, 1e-5),
                "sleeping translation mismatch for {direction:?}: {translation:?} != {expected_translation:?}"
            );

            let model_up = matrix.y_axis.truncate().normalize();
            let expected_axis = glam::Vec3::new(step_x, 0.0, step_z);
            assert!(
                model_up.abs_diff_eq(expected_axis, 1e-5),
                "sleeping body axis mismatch for {direction:?}: {model_up:?} != {expected_axis:?}"
            );
        }

        let baby_villager = EntityRenderInfo {
            position: Position::new(0.5, 64.6875, 0.5),
            is_sleeping: true,
            sleeping_direction: Some(BedDirection::South),
            sleeping_eye_height: 0.63,
            entity_kind: EntityKind::Villager,
            is_baby: true,
            ..Default::default()
        };
        let matrix = EntityRenderer::entity_matrix(&baby_villager, glam::DVec3::ZERO);
        assert!(
            matrix
                .w_axis
                .truncate()
                .abs_diff_eq(glam::Vec3::new(0.5, 64.6875, 0.5 - 0.53), 1e-5)
        );
    }

    #[test]
    fn dying_sleeper_takes_the_death_fall_not_the_bed_rotation() {
        use crate::entity::components::Position;
        use crate::world::block::BedDirection;

        let info = EntityRenderInfo {
            position: Position::new(2.0, 3.0, 4.0),
            is_sleeping: true,
            sleeping_direction: Some(BedDirection::North),
            sleeping_eye_height: 1.62,
            death_time: 5.0,
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
        // The bed offset still applies (`submit`), then only the death fall.
        let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0 + 1.52))
            * glam::Mat4::from_rotation_z(
                crate::renderer::pipelines::entity_renderer::death_fall_degrees(
                    5.0,
                    EntityKind::Player,
                )
                .to_radians(),
            )
            * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
        for (a, b) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
        {
            assert!((a - b).abs() < 1e-5, "{a} != {b}");
        }
    }

    #[test]
    fn sleeping_matrix_falls_back_to_body_yaw_without_bed_direction() {
        use crate::entity::components::Position;

        let info = EntityRenderInfo {
            position: Position::new(2.0, 3.0, 4.0),
            body_y_rot_deg: 37.0,
            is_sleeping: true,
            sleeping_direction: None,
            entity_kind: EntityKind::Player,
            ..Default::default()
        };
        let actual = EntityRenderer::entity_matrix(&info, glam::DVec3::ZERO);
        let expected = glam::Mat4::from_translation(glam::Vec3::new(2.0, 3.0, 4.0))
            * glam::Mat4::from_rotation_y(37.0_f32.to_radians())
            * glam::Mat4::from_rotation_z(90.0_f32.to_radians())
            * glam::Mat4::from_rotation_y(270.0_f32.to_radians())
            * glam::Mat4::from_scale(glam::Vec3::splat(PLAYER_MODEL_SCALE));
        for (a, b) in actual
            .to_cols_array()
            .into_iter()
            .zip(expected.to_cols_array())
        {
            assert!((a - b).abs() < 1e-5, "{a} != {b}");
        }
    }

    #[test]
    fn death_fall_matches_vanilla_boundaries_and_flip_overrides() {
        use pomme_registry::builtin::EntityKind;

        assert_eq!(super::death_fall_degrees(0.0, EntityKind::Zombie), 0.0);
        assert_eq!(super::death_fall_degrees(1.0, EntityKind::Zombie), 0.0);
        assert!(
            (super::death_fall_degrees(6.0, EntityKind::Zombie) - (0.4_f32.sqrt() * 90.0)).abs()
                < 1e-5
        );
        assert_eq!(super::death_fall_degrees(20.0, EntityKind::Zombie), 90.0);
        assert_eq!(super::death_fall_degrees(200.0, EntityKind::Zombie), 90.0);

        for kind in [
            EntityKind::Spider,
            EntityKind::CaveSpider,
            EntityKind::Endermite,
            EntityKind::Silverfish,
        ] {
            assert_eq!(
                super::death_fall_degrees(20.0, kind),
                180.0,
                "vanilla renderer override must use a 180-degree death flip for {kind:?}"
            );
        }
        for kind in [EntityKind::Squid, EntityKind::GlowSquid] {
            assert_eq!(
                super::death_fall_degrees(20.0, kind),
                0.0,
                "Vanilla SquidRenderer bypasses LivingEntityRenderer.setupRotations for {kind:?}"
            );
        }
    }

    /// Bakes every mob model; `generate_cube_vertices`' UV seam
    /// `debug_assert!` fires for any mesh that straddles its sheet.
    #[test]
    fn all_mob_meshes_bake() {
        super::mob_definitions();
    }

    #[test]
    fn a_glide_ramps_in_over_ten_ticks() {
        let pose = |ticks| {
            FallFlyingPose::new(ticks, 0.0, (0.0, 0.0), glam::DVec3::ZERO, glam::DVec3::ZERO)
        };
        assert_eq!(pose(5).scale(), 0.25);
        assert_eq!(pose(10).scale(), 1.0);
        assert_eq!(pose(40).scale(), 1.0);
    }

    #[test]
    fn a_glider_turns_from_its_look_to_its_motion() {
        let south = glam::DVec3::new(0.0, -0.1, 1.0);
        let east = glam::DVec3::new(1.0, -0.1, 0.0);
        // Looking south (yaw 0): moving south is no turn, `Math.signum(0)`.
        let along = FallFlyingPose::new(0, 0.0, (0.0, 0.0), south, south);
        assert_eq!(along.y_rot, Some(0.0));
        let across = FallFlyingPose::new(0, 0.0, (0.0, 0.0), east, east);
        assert!((across.y_rot.unwrap() - std::f32::consts::FRAC_PI_2).abs() < 1e-6);
        // Looking straight down there's no horizontal look to turn from.
        assert_eq!(
            FallFlyingPose::new(0, 0.0, (90.0, 0.0), south, south).y_rot,
            None
        );
        // The motion eases from last tick's.
        let halfway = FallFlyingPose::new(0, 0.5, (0.0, 0.0), south, east);
        assert!((halfway.y_rot.unwrap() - std::f32::consts::FRAC_PI_4).abs() < 1e-3);
    }

    #[test]
    fn a_fast_glider_swings_its_limbs_slower() {
        let pose = |v: glam::DVec3| FallFlyingPose::new(0, 0.0, (0.0, 0.0), v, v).speed_value;
        assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.3)), 1.0);
        // (0.4 / 0.2) cubed.
        assert_eq!(pose(glam::DVec3::new(0.0, 0.0, 0.4_f64.sqrt())), 8.0);
    }
}
