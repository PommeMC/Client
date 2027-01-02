//! Villager trades: vanilla `MerchantOffer` and its `ItemCost`.

use pomme_item::defaults::ItemKindExt;
use pomme_item::{ItemStack, ItemStackData};
use pomme_protocol::container::{TradeCost, TradeOffer};
#[cfg(test)]
use pomme_registry::builtin::ItemKind;

/// `ItemCost`: an item, a count and the exact components a payment carries.
#[derive(Clone, Debug, PartialEq)]
pub struct ItemCost {
    /// The cost's own stack, `ItemCost.itemStack`: its count is the base.
    pub stack: ItemStackData,
}

impl ItemCost {
    /// `ItemCost.test`: the item, with each exact component equal.
    // TODO: a component value the item's default already holds only matches
    // when the payment spells it the same way.
    pub fn test(&self, stack: &ItemStack) -> bool {
        let Some(stack) = stack.as_present() else {
            return false;
        };
        stack.kind == self.stack.kind
            && self.stack.component_patch.iter().all(|(kind, value)| {
                value.is_some_and(|value| stack.component_bytes(kind) == Some(value))
            })
    }
}

/// `MerchantOffer`.
#[derive(Clone, Debug, PartialEq)]
pub struct Offer {
    /// The offer's place in the server's list, which `select_trade` names.
    pub index: i32,
    pub cost_a: ItemCost,
    pub cost_b: Option<ItemCost>,
    pub result: ItemStack,
    pub uses: i32,
    pub max_uses: i32,
    pub xp: i32,
    pub special_price_diff: i32,
    pub price_multiplier: f32,
    pub demand: i32,
}

impl Offer {
    /// The offer a packet carried at `index`; `None` when its items are not
    /// this version's (the translation layer's stand-ins are air).
    pub fn from_wire(
        offer: &TradeOffer,
        index: usize,
        item: impl Fn(u32) -> Option<u32>,
    ) -> Option<Self> {
        let cost = |cost: &TradeCost| {
            let wire = pomme_protocol::item::ItemStack {
                item: item(cost.item)?,
                count: cost.count,
                patch: cost.components.clone(),
            };
            Some(ItemCost {
                stack: ItemStack::from_wire(&wire).as_present()?.clone(),
            })
        };
        let mut result = offer.result.clone();
        result.item = item(result.item)?;
        let result = ItemStack::from_wire(&result);
        if result.is_empty() {
            return None;
        }
        Some(Self {
            index: index as i32,
            cost_a: cost(&offer.cost_a)?,
            cost_b: match &offer.cost_b {
                Some(offer_cost) => Some(cost(offer_cost)?),
                None => None,
            },
            result,
            uses: offer.uses,
            max_uses: offer.max_uses,
            xp: offer.xp,
            special_price_diff: offer.special_price_diff,
            price_multiplier: offer.price_multiplier,
            demand: offer.demand,
        })
    }

    /// `MerchantOffer.getModifiedCostCount`.
    fn modified_count(&self, cost: &ItemCost) -> i32 {
        let base = cost.stack.count;
        let demand = (base.wrapping_mul(self.demand) as f32 * self.price_multiplier).floor() as i32;
        base.saturating_add(demand.max(0))
            .saturating_add(self.special_price_diff)
            .clamp(1, cost.stack.kind.max_stack_size().max(1))
    }

    /// `MerchantOffer.getBaseCostA`.
    pub fn base_cost_a(&self) -> ItemStack {
        ItemStack::from(self.cost_a.stack.clone())
    }

    /// `MerchantOffer.getCostA`: the base cost with demand and the special
    /// price in its count.
    pub fn cost_a(&self) -> ItemStack {
        let mut stack = self.cost_a.stack.clone();
        stack.count = self.modified_count(&self.cost_a);
        ItemStack::from(stack)
    }

    /// `MerchantOffer.getCostB`: empty without a second cost.
    pub fn cost_b(&self) -> ItemStack {
        self.cost_b
            .as_ref()
            .map_or(ItemStack::Empty, |cost| ItemStack::from(cost.stack.clone()))
    }

    /// `MerchantOffer.isOutOfStock`.
    pub fn is_out_of_stock(&self) -> bool {
        self.uses >= self.max_uses
    }

    /// `MerchantOffer.satisfiedBy`.
    pub fn satisfied_by(&self, a: &ItemStack, b: &ItemStack) -> bool {
        if !self.cost_a.test(a) || a.count() < self.modified_count(&self.cost_a) {
            return false;
        }
        match &self.cost_b {
            Some(cost) => cost.test(b) && b.count() >= cost.stack.count,
            None => b.is_empty(),
        }
    }

    /// `MerchantOffer.take`: the payments shrink by the costs, if they pay.
    pub fn take(&self, a: &mut ItemStack, b: &mut ItemStack) -> bool {
        if !self.satisfied_by(a, b) {
            return false;
        }
        a.split(self.cost_a().count() as u32);
        b.split(self.cost_b().count() as u32);
        true
    }
}

/// `MerchantOffers.getRecipeFor`: the offer at `hint`, an index in the
/// server's list, when it takes the payment, else the first that does, or
/// none.
pub fn recipe_for(offers: &[Offer], a: &ItemStack, b: &ItemStack, hint: i32) -> Option<usize> {
    if hint > 0 && offers.last().is_some_and(|last| hint <= last.index) {
        return offers
            .iter()
            .position(|offer| offer.index == hint)
            .filter(|&at| offers[at].satisfied_by(a, b));
    }
    offers.iter().position(|offer| offer.satisfied_by(a, b))
}

/// The offer's item as the stack a payment would be, for tests.
#[cfg(test)]
pub fn offer(cost: (ItemKind, i32), result: (ItemKind, i32)) -> Offer {
    Offer {
        index: 0,
        cost_a: ItemCost {
            stack: ItemStackData::new(cost.0, cost.1),
        },
        cost_b: None,
        result: ItemStack::new(result.0, result.1),
        uses: 0,
        max_uses: 12,
        xp: 2,
        special_price_diff: 0,
        price_multiplier: 0.05,
        demand: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn demand_and_the_special_price_move_the_cost_within_one_stack() {
        let mut emerald = offer((ItemKind::Emerald, 10), (ItemKind::Bread, 4));
        assert_eq!(emerald.cost_a().count(), 10);
        // floor(10 * 20 * 0.05) = 10 more.
        emerald.demand = 20;
        assert_eq!(emerald.cost_a().count(), 20);
        emerald.special_price_diff = -30;
        assert_eq!(emerald.cost_a().count(), 1);
        emerald.special_price_diff = 100;
        assert_eq!(emerald.cost_a().count(), 64);
        // Negative demand never discounts.
        emerald.special_price_diff = 0;
        emerald.demand = -20;
        assert_eq!(emerald.cost_a().count(), 10);
    }

    #[test]
    fn a_payment_needs_the_item_and_the_modified_count() {
        let mut trade = offer((ItemKind::Emerald, 3), (ItemKind::Bread, 1));
        let emeralds = |n| ItemStack::new(ItemKind::Emerald, n);
        assert!(trade.satisfied_by(&emeralds(3), &ItemStack::Empty));
        assert!(!trade.satisfied_by(&emeralds(2), &ItemStack::Empty));
        assert!(!trade.satisfied_by(&ItemStack::new(ItemKind::Stone, 3), &ItemStack::Empty));
        // A second payment the offer doesn't ask for is refused.
        assert!(!trade.satisfied_by(&emeralds(3), &ItemStack::new(ItemKind::Stone, 1)));
        trade.special_price_diff = 1;
        assert!(!trade.satisfied_by(&emeralds(3), &ItemStack::Empty));
    }

    #[test]
    fn the_hint_is_tried_alone_when_inside_the_list() {
        // The server's offer 1 had an item this version lacks.
        let offers = [
            (0, offer((ItemKind::Emerald, 1), (ItemKind::Bread, 1))),
            (2, offer((ItemKind::Emerald, 1), (ItemKind::Apple, 1))),
            (3, offer((ItemKind::Stick, 1), (ItemKind::Apple, 1))),
        ]
        .map(|(index, offer)| Offer { index, ..offer });
        let emerald = ItemStack::new(ItemKind::Emerald, 1);
        let none = ItemStack::Empty;
        assert_eq!(recipe_for(&offers, &emerald, &none, 0), Some(0));
        assert_eq!(recipe_for(&offers, &emerald, &none, 2), Some(1));
        assert_eq!(recipe_for(&offers, &emerald, &none, 3), None);
        assert_eq!(recipe_for(&offers, &emerald, &none, 1), None);
        // Out of the list's range, the first match wins.
        assert_eq!(recipe_for(&offers, &emerald, &none, 7), Some(0));
        assert_eq!(recipe_for(&offers, &emerald, &none, -1), Some(0));
    }
}
