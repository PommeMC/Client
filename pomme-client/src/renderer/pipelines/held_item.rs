use glam::{Mat3, Mat4, Vec3};
use pomme_item::components::SwingAnimationType;

use crate::renderer::camera::CameraUniform;
use crate::renderer::chunk::atlas::TextureAtlas;
use crate::renderer::chunk::block_lighter::LightLevels;
use crate::renderer::entity_model::{SpearTiming, first_person_attack, first_person_use};
use crate::renderer::pipelines::glint::Foil;
use crate::renderer::pipelines::hand;
use crate::renderer::pipelines::item_display::{DisplayKeys, DisplayResolver, DisplayTransform};
use crate::renderer::pipelines::item_entity::{
    self, ItemEntityPipeline, ItemMarks, ItemPipelineShared,
};
use crate::renderer::pipelines::lightmap::Lightmap;
use crate::renderer::rhi;
use crate::world::block::item_model::DisplayContext;
use crate::world::block::model::{CardinalLightType, ModelInputs};

pub struct HeldItemInfo {
    /// The item model whose `display` places it.
    pub display: Option<String>,
    /// The baked mesh this stack draws with
    /// (`BlockRenderAssets::resolve_item`).
    pub model: String,
    pub item_tints: Vec<u32>,
    pub has_3d_model: bool,
    pub crossbow: bool,
    pub charged_crossbow: bool,
    /// The item model's `swap_animation_scale`.
    pub swap_scale: f32,
    /// A `ShieldItem`, which raises without the block pose's turn.
    pub shield: bool,
    pub foil: Foil,
}

/// How one hand is moving this frame.
#[derive(Clone, Copy, Default)]
pub struct HandMotion {
    pub swing_progress: f32,
    /// The type of the swing running on this hand.
    pub swing_kind: Option<SwingAnimationType>,
    pub use_anim: Option<UseAnim>,
    /// Riptide's spin attack.
    pub spinning: bool,
    /// How far the hand is lowered to swap items.
    pub lowered: f32,
}

/// One first-person hand holding an item (vanilla `submitArmWithItem` for a
/// non-empty stack).
pub struct HeldHand<'a> {
    pub item: &'a HeldItemInfo,
    pub main_hand: bool,
    pub right_arm: bool,
    pub motion: HandMotion,
}

/// An item in a hand of the inventory's player preview (vanilla
/// `ItemInHandLayer.submitArmWithItem` drawn under `ENTITY_IN_UI` light).
pub struct PreviewHand<'a> {
    pub item: &'a HeldItemInfo,
    pub right_arm: bool,
    /// The hand's transform, up to the item's display transform.
    pub hand: Mat4,
}

/// A hand's first-person use animation (vanilla
/// `FirstPersonHandsAndItemsRenderer`'s use-animation switch).
#[derive(Clone, Copy)]
pub enum UseAnim {
    /// Eating or drinking.
    Eat(EatAnim),
    /// A shield held up: its blocking display, without the swing.
    Block,
    /// A bow drawn for `time_held` ticks, partial ones included.
    Bow { time_held: f32 },
    /// A trident held back to throw.
    Trident { time_held: f32 },
    /// A crossbow loading, full after `charge_duration` ticks.
    Crossbow {
        time_held: f32,
        charge_duration: f32,
    },
    /// A brush sweeping; `remaining` is `useItemRemaining`.
    Brush { remaining: i32, partial_tick: f32 },
    /// A bundle, which keeps swinging.
    Bundle,
    /// A kinetic weapon lowered to charge.
    Spear {
        time_held: f32,
        weapon: SpearTiming,
        ticks_since_hit: f32,
    },
    /// Any other use, which holds the item still.
    Still,
}

/// The inputs to vanilla `applyEatTransform`.
#[derive(Clone, Copy)]
pub struct EatAnim {
    /// Vanilla `useItemRemaining - partialTick + 1`.
    pub curr_usage_time: f32,
    pub duration: f32,
}

/// Vanilla `ItemInHandRenderer.HandRenderSelection`: which hands first
/// person draws.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandRenderSelection {
    pub main: bool,
    pub off: bool,
}

impl HandRenderSelection {
    pub const BOTH: Self = Self {
        main: true,
        off: true,
    };
    pub const MAIN_ONLY: Self = Self {
        main: true,
        off: false,
    };
    pub const OFF_ONLY: Self = Self {
        main: false,
        off: true,
    };
    pub const NONE: Self = Self {
        main: false,
        off: false,
    };
}

/// One display context's keys for the right then the left hand: the left
/// hand tries its own key first, then the right's, and mirrors whichever it
/// finds (vanilla `ItemTransform.apply`'s left-hand fix).
type HandKeys = [DisplayKeys; 2];

const FIRST_PERSON_KEYS: HandKeys = [
    &["firstperson_righthand"],
    &["firstperson_lefthand", "firstperson_righthand"],
];
const THIRD_PERSON_KEYS: HandKeys = [
    &["thirdperson_righthand"],
    &["thirdperson_lefthand", "thirdperson_righthand"],
];

/// `computeFoilDecalPose`'s scale in first person.
const FIRST_PERSON_FOIL_DECAL: f32 = 0.75;

pub struct HeldItemPipeline {
    pipeline: rhi::backend::RenderPipeline,
    shared: ItemPipelineShared,
    /// The player preview's own camera and instances, as first person draws
    /// in the same frame.
    preview: ItemPipelineShared,
    display: DisplayResolver,
}

impl HeldItemPipeline {
    pub fn new(
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
        atlas: &TextureAtlas,
        inputs: &ModelInputs,
        lightmap: &Lightmap,
    ) -> Self {
        let shared = ItemPipelineShared::new(device, atlas, lightmap, "held_item");
        let preview = ItemPipelineShared::new(device, atlas, lightmap, "preview_item");
        let pipeline = item_entity::create_pipeline(device, targets, shared.pipeline_layout);
        Self {
            pipeline,
            shared,
            preview,
            display: DisplayResolver::new(inputs),
        }
    }

    pub fn rebind_atlas(&mut self, device: &rhi::backend::Device, atlas: &TextureAtlas) {
        self.shared.rebind_atlas(device, atlas);
        self.preview.rebind_atlas(device, atlas);
    }

    pub(crate) fn reload_display(&mut self, inputs: &ModelInputs) {
        self.display = DisplayResolver::new(inputs);
    }

    /// `item`'s display in one hand under `keys`, mirrored for the left.
    fn hand_display(
        &self,
        keys: HandKeys,
        item: &HeldItemInfo,
        default: DisplayTransform,
        right_arm: bool,
    ) -> DisplayTransform {
        if right_arm {
            self.display
                .resolve(item.display.as_deref(), keys[0], default)
        } else {
            self.display
                .resolve(item.display.as_deref(), keys[1], default)
                .mirrored()
        }
    }

    /// `item`'s display in `context`; `NONE` has none, and `ItemTransforms`
    /// leaves a missing one `NO_TRANSFORM`.
    pub fn context_display(
        &self,
        item: &HeldItemInfo,
        context: DisplayContext,
    ) -> DisplayTransform {
        use DisplayContext as C;
        let keys: DisplayKeys = match context {
            C::ThirdPersonLeftHand | C::ThirdPersonRightHand => {
                return self.third_person_display(item, context == C::ThirdPersonRightHand);
            }
            C::FirstPersonLeftHand | C::FirstPersonRightHand => {
                let right_arm = context == C::FirstPersonRightHand;
                let default = default_first_person(item.has_3d_model, right_arm);
                return self.hand_display(FIRST_PERSON_KEYS, item, default, right_arm);
            }
            C::None => return DisplayTransform::IDENTITY,
            C::Head => &["head"],
            C::Gui => &["gui"],
            C::Ground => &["ground"],
            C::Fixed => &["fixed"],
            C::OnShelf => &["on_shelf"],
        };
        self.display
            .resolve(item.display.as_deref(), keys, DisplayTransform::IDENTITY)
    }

    /// `item`'s `thirdperson_*hand` display, as an arm holds it.
    pub fn third_person_display(&self, item: &HeldItemInfo, right_arm: bool) -> DisplayTransform {
        let default = default_third_person(item.has_3d_model);
        self.hand_display(THIRD_PERSON_KEYS, item, default, right_arm)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn update_and_draw(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        aspect: f32,
        hud_fov: f32,
        hands: &[HeldHand<'_>],
        meshes: &ItemEntityPipeline,
        bob: Mat4,
        hand_pose: Mat4,
        light: LightLevels,
        cardinal_light: CardinalLightType,
        glint: [f32; 4],
    ) {
        let uniform = CameraUniform::with_view_proj(hand::projection(aspect, hud_fov) * bob)
            .with_cardinal_light(cardinal_light)
            .with_glint(glint);
        self.shared.update_camera(frame, &uniform);

        let tint_count = hands.iter().map(|hand| hand.item.item_tints.len()).sum();
        self.shared
            .begin_frame(device, frame, hands.len(), tint_count);
        self.shared.bind(pass, frame, self.pipeline);
        for hand in hands {
            let item = hand.item;
            let Some(mesh) = meshes.mesh_handle(&item.model) else {
                continue;
            };
            let default = default_first_person(item.has_3d_model, hand.right_arm);
            let display = self.hand_display(FIRST_PERSON_KEYS, item, default, hand.right_arm);
            let invert = hand::arm_invert(hand.right_arm);
            let arm = arm_transform(hand, invert);
            let model = arm * display.to_matrix();
            let instance = self.shared.push_item(
                frame,
                &model,
                Mat3::from_mat4(hand_pose),
                light.lane(),
                &item.item_tints,
                ItemMarks {
                    glint: item.foil.instance(mesh.glint, FIRST_PERSON_FOIL_DECAL),
                    ..ItemMarks::default()
                },
            );
            pass.set_vertex_buffer(0, mesh.buffer);
            pass.draw(mesh.vertex_count, 1, 0, instance);
        }
    }

    /// Draws the preview's held items: `view_proj` is the preview's, and
    /// `normal_basis` turns its space into the GUI view space vanilla lights.
    #[allow(clippy::too_many_arguments)]
    pub fn draw_preview(
        &mut self,
        device: &rhi::backend::Device,
        pass: &mut rhi::backend::RenderPassEncoder,
        frame: usize,
        view_proj: Mat4,
        normal_basis: Mat3,
        hands: &[PreviewHand<'_>],
        meshes: &ItemEntityPipeline,
        glint: [f32; 4],
    ) {
        let uniform = CameraUniform::with_view_proj(view_proj)
            .with_entity_in_ui_light()
            .with_glint(glint);
        self.preview.update_camera(frame, &uniform);
        let tint_count = hands.iter().map(|hand| hand.item.item_tints.len()).sum();
        self.preview
            .begin_frame(device, frame, hands.len(), tint_count);
        self.preview.bind(pass, frame, self.pipeline);
        for hand in hands {
            let item = hand.item;
            let Some(mesh) = meshes.mesh_handle(&item.model) else {
                continue;
            };
            let display = self.third_person_display(item, hand.right_arm);
            let instance = self.preview.push_item(
                frame,
                &(hand.hand * display.to_matrix()),
                normal_basis,
                LightLevels::FULL_BRIGHT.lane(),
                &item.item_tints,
                ItemMarks {
                    glint: item.foil.instance(mesh.glint, 1.0),
                    ..ItemMarks::default()
                },
            );
            pass.set_vertex_buffer(0, mesh.buffer);
            pass.draw(mesh.vertex_count, 1, 0, instance);
        }
    }

    pub fn recreate_pipeline(
        &mut self,
        device: &rhi::backend::Device,
        targets: rhi::backend::PipelineTargets,
    ) {
        self.pipeline.destroy(device);
        self.pipeline = item_entity::create_pipeline(device, targets, self.shared.pipeline_layout);
    }

    pub fn destroy(&mut self, device: &rhi::backend::Device) {
        self.pipeline.destroy(device);
        self.shared.destroy(device);
        self.preview.destroy(device);
    }
}

/// Vanilla `ItemInHandRenderer.applyItemArmTransform` (inverseArmHeight 0):
/// `invert` is [`hand::arm_invert`].
fn item_arm_matrix(invert: f32, lowered: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(invert * 0.56, -0.52 + lowered * -0.6, -0.72))
}

/// Vanilla `submitArmWithItem`: where one hand's item sits, up to its
/// display transform.
fn arm_transform(hand: &HeldHand<'_>, invert: f32) -> Mat4 {
    let item = hand.item;
    let base = item_arm_matrix(invert, item.swap_scale * hand.motion.lowered);
    let swing = hand.motion.swing_progress;
    if item.crossbow {
        if let Some(UseAnim::Crossbow {
            time_held,
            charge_duration,
        }) = hand.motion.use_anim
            && !item.charged_crossbow
        {
            return base * crossbow_matrix(time_held, charge_duration, invert);
        }
        let held = base * swing_matrix(swing, invert);
        // A charged one held still in the main hand turns to the crosshair.
        return if item.charged_crossbow && hand.main_hand && swing < 0.001 {
            held * Mat4::from_translation(Vec3::new(invert * -0.641864, 0.0, 0.0))
                * Mat4::from_rotation_y((invert * 10.0).to_radians())
        } else {
            held
        };
    }
    match hand.motion.use_anim {
        Some(UseAnim::Eat(anim)) => {
            eat_item_matrix(anim, invert, item.swap_scale * hand.motion.lowered)
        }
        Some(UseAnim::Block) if item.shield => base,
        Some(UseAnim::Block) => base * block_matrix(invert),
        Some(UseAnim::Bow { time_held }) => base * bow_matrix(time_held, invert),
        Some(UseAnim::Trident { time_held }) => base * trident_matrix(time_held, invert),
        Some(UseAnim::Brush {
            remaining,
            partial_tick,
        }) => base * brush_matrix(remaining, partial_tick, hand.right_arm),
        Some(UseAnim::Bundle) => base * swing_matrix(swing, invert),
        Some(UseAnim::Spear {
            time_held,
            weapon,
            ticks_since_hit,
        }) => base * first_person_use(weapon, time_held, ticks_since_hit, invert),
        Some(UseAnim::Crossbow { .. } | UseAnim::Still) => base,
        None if hand.motion.spinning => {
            base * Mat4::from_translation(Vec3::new(invert * -0.4, 0.8, 0.3))
                * Mat4::from_rotation_y((invert * 65.0).to_radians())
                * Mat4::from_rotation_z((invert * -85.0).to_radians())
        }
        None => match hand.motion.swing_kind {
            Some(SwingAnimationType::Whack) => base * swing_matrix(swing, invert),
            Some(SwingAnimationType::Stab) => base * first_person_attack(swing, invert),
            Some(SwingAnimationType::None) | None => base,
        },
    }
}

/// Vanilla `swingArm`.
fn swing_matrix(swing_progress: f32, invert: f32) -> Mat4 {
    let a = swing_progress;
    let sq = a.sqrt();
    let pi = std::f32::consts::PI;

    Mat4::from_translation(Vec3::new(
        invert * -0.4 * (sq * pi).sin(),
        0.2 * (sq * pi * 2.0).sin(),
        -0.2 * (a * pi).sin(),
    )) * Mat4::from_rotation_y((invert * (45.0 + (a * a * pi).sin() * -20.0)).to_radians())
        * Mat4::from_rotation_z((invert * (sq * pi).sin() * -20.0).to_radians())
        * Mat4::from_rotation_x(((sq * pi).sin() * -80.0).to_radians())
        * Mat4::from_rotation_y((invert * -45.0).to_radians())
}

/// The shake of a charge past a tenth of full `power`.
fn charge_shake(time_held: f32, power: f32) -> f32 {
    if power > 0.1 {
        ((time_held - 0.1) * 1.3).sin() * (power - 0.1)
    } else {
        0.0
    }
}

/// The end of the bow, crossbow and trident branches: shaken, pulled by
/// `power` and stretched.
fn charged_matrix(time_held: f32, power: f32, pull: f32, invert: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(
        0.0,
        charge_shake(time_held, power) * 0.004,
        power * pull,
    )) * Mat4::from_scale(Vec3::new(1.0, 1.0, 1.0 + power * 0.2))
        * Mat4::from_rotation_y((invert * -45.0f32).to_radians())
}

/// The crossbow's loading pose.
fn crossbow_matrix(time_held: f32, charge_duration: f32, invert: f32) -> Mat4 {
    let power = (time_held / charge_duration).min(1.0);
    Mat4::from_translation(Vec3::new(invert * -0.4785682, -0.094387, 0.05731531))
        * Mat4::from_rotation_x((-11.935f32).to_radians())
        * Mat4::from_rotation_y((invert * 65.3f32).to_radians())
        * Mat4::from_rotation_z((invert * -9.785f32).to_radians())
        * charged_matrix(time_held, power, 0.04, invert)
}

/// Vanilla `case TRIDENT`.
fn trident_matrix(time_held: f32, invert: f32) -> Mat4 {
    let power = (time_held / 10.0).min(1.0);
    Mat4::from_translation(Vec3::new(invert * -0.5, 0.7, 0.1))
        * Mat4::from_rotation_x((-55.0f32).to_radians())
        * Mat4::from_rotation_y((invert * 35.3f32).to_radians())
        * Mat4::from_rotation_z((invert * -9.785f32).to_radians())
        * charged_matrix(time_held, power, 0.2, invert)
}

/// Vanilla `applyBrushTransform`.
fn brush_matrix(remaining: i32, partial_tick: f32, right_arm: bool) -> Mat4 {
    let since = (remaining % 10) as f32 - partial_tick + 1.0;
    let used = 1.0 - since / 10.0;
    let swipe = (-15.0 + 75.0 * (used * std::f32::consts::TAU).cos()).to_radians();
    if right_arm {
        Mat4::from_translation(Vec3::new(-0.25, 0.22, 0.35))
            * Mat4::from_rotation_x((-80.0f32).to_radians())
            * Mat4::from_rotation_y(90.0f32.to_radians())
            * Mat4::from_rotation_x(swipe)
    } else {
        Mat4::from_translation(Vec3::new(0.1, 0.83, 0.35))
            * Mat4::from_rotation_x((-80.0f32).to_radians())
            * Mat4::from_rotation_y((-90.0f32).to_radians())
            * Mat4::from_rotation_x(swipe)
            * Mat4::from_translation(Vec3::new(-0.3, 0.22, 0.35))
    }
}

// Vanilla ItemInHandRenderer: applyEatTransform then applyItemArmTransform
// (EAT/DRINK skip the usual pre-transform).
fn eat_item_matrix(anim: EatAnim, invert: f32, lowered: f32) -> Mat4 {
    let scaled = anim.curr_usage_time / anim.duration;
    // The chew bob runs after the first 20% of the eat, oscillating every 4
    // ticks; the jiggle shoves the item into the mouth over the last bite.
    let bob = if scaled < 0.8 {
        ((anim.curr_usage_time / 4.0 * std::f32::consts::PI).cos() * 0.1).abs()
    } else {
        0.0
    };
    let jiggle = 1.0 - (scaled as f64).powf(27.0) as f32;

    Mat4::from_translation(Vec3::new(invert * jiggle * 0.6, bob + jiggle * -0.5, 0.0))
        * Mat4::from_rotation_y((invert * jiggle * 90.0).to_radians())
        * Mat4::from_rotation_x((jiggle * 10.0).to_radians())
        * Mat4::from_rotation_z((invert * jiggle * 30.0).to_radians())
        * item_arm_matrix(invert, lowered)
}

/// The fallback first-person display: `block/block.json`'s for the hand, or
/// `item/generated.json`'s right-hand one, which its left hand reuses.
fn default_first_person(has_3d_model: bool, right_arm: bool) -> DisplayTransform {
    if has_3d_model {
        DisplayTransform {
            rotation: Vec3::new(0.0, if right_arm { 45.0 } else { 225.0 }, 0.0),
            translation: Vec3::ZERO,
            scale: Vec3::splat(0.40),
        }
    } else {
        DisplayTransform {
            rotation: Vec3::new(0.0, -90.0, 25.0),
            translation: Vec3::new(1.13, 3.2, 1.13) / 16.0,
            scale: Vec3::splat(0.68),
        }
    }
}

/// Vanilla `case BOW`.
fn bow_matrix(time_held: f32, invert: f32) -> Mat4 {
    let pull = time_held / 20.0;
    let power = ((pull * pull + pull * 2.0) / 3.0).min(1.0);
    Mat4::from_translation(Vec3::new(invert * -0.2785682, 0.18344387, 0.15731531))
        * Mat4::from_rotation_x((-13.935f32).to_radians())
        * Mat4::from_rotation_y((invert * 35.3f32).to_radians())
        * Mat4::from_rotation_z((invert * -9.785f32).to_radians())
        * charged_matrix(time_held, power, 0.04, invert)
}

/// Vanilla `FirstPersonHandsAndItemsRenderer`'s `BLOCK` pose for an item
/// other than a shield.
fn block_matrix(invert: f32) -> Mat4 {
    Mat4::from_translation(Vec3::new(invert * -0.14142136, 0.08, 0.14142136))
        * Mat4::from_rotation_x((-102.25f32).to_radians())
        * Mat4::from_rotation_y((invert * 13.365f32).to_radians())
        * Mat4::from_rotation_z((invert * 78.05f32).to_radians())
}

/// The fallback third-person right-hand display: `block/block.json`'s or
/// `item/generated.json`'s.
/// Vanilla `ItemInHandLayer.submitArmWithItem` after `translateToHand`:
/// from an arm's frame to the item's, up to its display transform.
pub fn arm_to_item(right_arm: bool, baby: bool) -> Mat4 {
    // `useBabyOffset`.
    let offset = if baby {
        Vec3::new(0.0, 1.0, -4.5)
    } else {
        Vec3::new(1.0, 2.0, -10.0)
    };
    let side = if right_arm { 1.0 } else { -1.0 };
    Mat4::from_rotation_x(-std::f32::consts::FRAC_PI_2)
        * Mat4::from_rotation_y(std::f32::consts::PI)
        * Mat4::from_translation(offset * Vec3::new(side, 1.0, 1.0) / 16.0)
}

fn default_third_person(has_3d_model: bool) -> DisplayTransform {
    if has_3d_model {
        DisplayTransform {
            rotation: Vec3::new(75.0, 45.0, 0.0),
            translation: Vec3::new(0.0, 2.5, 0.0) / 16.0,
            scale: Vec3::splat(0.375),
        }
    } else {
        DisplayTransform {
            rotation: Vec3::ZERO,
            translation: Vec3::new(0.0, 3.0, 1.0) / 16.0,
            scale: Vec3::splat(0.55),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `m` reflected across the X axis, as the left hand mirrors the right.
    fn mirror(m: Mat4) -> Mat4 {
        let flip = Mat4::from_scale(Vec3::new(-1.0, 1.0, 1.0));
        flip * m * flip
    }

    #[test]
    fn the_left_arm_mirrors_the_right() {
        for swing in [0.0, 0.3, 0.7, 1.0] {
            assert!(
                swing_matrix(swing, -1.0).abs_diff_eq(mirror(swing_matrix(swing, 1.0)), 1e-5),
                "swing {swing}"
            );
        }
        let anim = EatAnim {
            curr_usage_time: 12.0,
            duration: 32.0,
        };
        assert!(
            eat_item_matrix(anim, -1.0, 0.0)
                .abs_diff_eq(mirror(eat_item_matrix(anim, 1.0, 0.0)), 1e-5)
        );
        let display = default_first_person(false, true);
        assert!(
            display
                .mirrored()
                .to_matrix()
                .abs_diff_eq(mirror(display.to_matrix()), 1e-5)
        );
    }
}
