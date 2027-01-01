//! Vanilla `AvatarRenderer.getArmPose`, shared by the local player and the
//! others.

use pomme_item::ItemStackData;
use pomme_item::components::{ItemUseAnimation, KineticWeapon, SwingAnimationType};
use pomme_protocol::serverbound::InteractionHand;
use pomme_registry::builtin::ItemKind;

use crate::net::registry_holder::RegistryHolder;
use crate::player::interaction::is_charged_crossbow;
use crate::player::item_use;
use crate::recipe::ItemTags;
use crate::renderer::entity_model::{ArmPose, AvatarPose, SpearTiming, UsingPose};

/// What a player's hands hold and do.
pub struct Hands<'a> {
    pub main_right: bool,
    /// Main hand then offhand.
    pub stacks: [Option<&'a ItemStackData>; 2],
    /// The hand in use and `getTicksUsingItem(partialTick)`.
    pub using: Option<(InteractionHand, f32)>,
    /// `getCurrentSwing`'s hand and type.
    pub swing: Option<(InteractionHand, SwingAnimationType)>,
    /// `isSwinging`.
    pub swinging: bool,
}

impl Hands<'_> {
    fn stack(&self, hand: InteractionHand) -> Option<&ItemStackData> {
        self.stacks[usize::from(hand == InteractionHand::OffHand)]
    }

    fn is_right(&self, hand: InteractionHand) -> bool {
        (hand == InteractionHand::MainHand) == self.main_right
    }

    /// The hands' part of an [`AvatarPose`]; the body's is left default.
    pub fn pose(&self, tags: &ItemTags, registries: &RegistryHolder) -> AvatarPose {
        let using = self.using.and_then(|(hand, ticks)| {
            let stack = self.stack(hand)?;
            let duration = item_use::use_duration(stack, registries);
            Some(UsingPose {
                right_arm: self.is_right(hand),
                ticks,
                duration,
                spear: spear_timing(stack),
                crossbow_charge_duration: if stack.kind == ItemKind::Crossbow {
                    item_use::crossbow_charge_duration(stack, registries) as f32
                } else {
                    0.0
                },
            })
        });
        let [main, off] = [InteractionHand::MainHand, InteractionHand::OffHand]
            .map(|hand| self.arm_pose(hand, using.as_ref(), tags));
        // A two-handed main pose leaves the offhand only holding.
        let off = if main.is_two_handed() {
            ArmPose::for_hand(self.stack(InteractionHand::OffHand).is_some(), false)
        } else {
            off
        };
        AvatarPose {
            arm_poses: if self.main_right {
                [main, off]
            } else {
                [off, main]
            },
            main_right: self.main_right,
            using,
            swing_arm: self.swing.map(|(hand, kind)| (self.is_right(hand), kind)),
            main_spear: self.stack(InteractionHand::MainHand).and_then(spear_timing),
            ..Default::default()
        }
    }

    fn arm_pose(
        &self,
        hand: InteractionHand,
        using: Option<&UsingPose>,
        tags: &ItemTags,
    ) -> ArmPose {
        let Some(stack) = self.stack(hand) else {
            return ArmPose::Empty;
        };
        if !self.swinging && is_charged_crossbow(stack) {
            return ArmPose::CrossbowHold;
        }
        let used = using.is_some_and(|using| {
            using.right_arm == self.is_right(hand) && using.ticks < using.duration as f32
        });
        if used {
            let pose = match item_use::use_animation(stack) {
                ItemUseAnimation::Block => Some(ArmPose::Block),
                ItemUseAnimation::Bow => Some(ArmPose::BowAndArrow),
                ItemUseAnimation::Trident => Some(ArmPose::ThrowTrident),
                ItemUseAnimation::Crossbow => Some(ArmPose::CrossbowCharge),
                ItemUseAnimation::Spyglass => Some(ArmPose::Spyglass),
                ItemUseAnimation::TootHorn => Some(ArmPose::TootHorn),
                ItemUseAnimation::Brush => Some(ArmPose::Brush),
                ItemUseAnimation::Spear => Some(ArmPose::Spear),
                _ => None,
            };
            if let Some(pose) = pose {
                return pose;
            }
        }
        let stabbing = self.swing.is_some_and(|(swing_hand, kind)| {
            swing_hand == hand && kind == SwingAnimationType::Stab
        });
        if stabbing || tags.is_tagged("spears", stack.kind) {
            ArmPose::Spear
        } else {
            ArmPose::Item
        }
    }
}

fn spear_timing(stack: &ItemStackData) -> Option<SpearTiming> {
    stack
        .component::<KineticWeapon>()
        .map(|weapon| SpearTiming::new(&weapon))
}
