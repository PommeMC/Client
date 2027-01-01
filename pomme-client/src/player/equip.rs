//! Vanilla `FirstPersonHandsAndItems`: the items the first-person hands show,
//! lowered and raised as they change.

use pomme_item::ItemStackData;
use pomme_item::components::Damage;

use crate::player::interaction::InteractionHand;
use crate::renderer::entity_model::lerp;

/// The most a hand moves in one tick.
const STEP: f32 = 0.4;
/// Below this height the hand is out of view and takes the new item.
const HIDDEN_HEIGHT: f32 = 0.1;

#[derive(Default)]
pub struct HandEquip {
    /// Main hand then off hand.
    visible: [Option<ItemStackData>; 2],
    height: [f32; 2],
    previous: [f32; 2],
}

impl HandEquip {
    /// `animated` is each new item model's `hand_animation_on_swap`;
    /// `swap_scale` is `getItemSwapScale(1.0)`.
    pub fn tick(
        &mut self,
        next: [Option<&ItemStackData>; 2],
        animated: [bool; 2],
        swap_scale: f32,
        hands_busy: bool,
    ) {
        self.previous = self.height;
        for hand in 0..2 {
            if !animated[hand] || matches_ignoring_damage(self.visible[hand].as_ref(), next[hand]) {
                self.visible[hand] = next[hand].cloned();
            }
            let step = if hands_busy {
                -STEP
            } else {
                let target = if self.visible[hand].as_ref() != next[hand] {
                    0.0
                } else if hand == InteractionHand::MainHand as usize {
                    swap_scale.powi(3)
                } else {
                    1.0
                };
                (target - self.height[hand]).clamp(-STEP, STEP)
            };
            self.height[hand] = (self.height[hand] + step).clamp(0.0, 1.0);
            if self.height[hand] < HIDDEN_HEIGHT {
                self.visible[hand] = next[hand].cloned();
            }
        }
    }

    /// Vanilla `itemUsed`.
    pub fn item_used(&mut self, hand: InteractionHand) {
        self.height[hand as usize] = 0.0;
    }

    pub fn visible(&self) -> [Option<&ItemStackData>; 2] {
        self.visible.each_ref().map(Option::as_ref)
    }

    /// How far down a hand is, before the model's `swap_animation_scale`.
    pub fn lowered(&self, hand: InteractionHand, partial_tick: f32) -> f32 {
        let hand = hand as usize;
        1.0 - lerp(partial_tick, self.previous[hand], self.height[hand])
    }
}

/// `ItemStack.matchesIgnoringComponents` with `ignoreSwapAnimation`, which
/// only `damage` has.
fn matches_ignoring_damage(a: Option<&ItemStackData>, b: Option<&ItemStackData>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let undamaged = |stack: &ItemStackData| stack.clone().without::<Damage>();
            a.count == b.count && undamaged(a).is_same_item_and_components(&undamaged(b))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    #[test]
    fn a_new_item_is_shown_once_the_hand_is_down() {
        let stick = ItemStackData::new(ItemKind::Stick, 1);
        let apple = ItemStackData::new(ItemKind::Apple, 1);
        let mut equip = HandEquip::default();
        let tick = |equip: &mut HandEquip, stack: &ItemStackData| {
            equip.tick([Some(stack), None], [true; 2], 1.0, false)
        };
        for _ in 0..4 {
            tick(&mut equip, &stick);
        }
        assert_eq!(equip.lowered(InteractionHand::MainHand, 1.0), 0.0);
        tick(&mut equip, &apple);
        assert_eq!(equip.visible()[0], Some(&stick));
        tick(&mut equip, &apple);
        tick(&mut equip, &apple);
        assert_eq!(equip.visible()[0], Some(&apple));
    }
}
