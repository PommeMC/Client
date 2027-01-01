use pomme_item::components::EquipmentSlot;
use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::ItemKind;

pub const PLAYER_SLOTS: usize = 46;
pub const HOTBAR_START: usize = 36;
const HOTBAR_END: usize = 45;
pub const MAIN_START: usize = 9;
const MAIN_END: usize = 36;
pub const ARMOR_START: usize = 5;
pub const ARMOR_END: usize = 9;
/// The equipment the armor slots hold, in slot order.
pub const ARMOR_EQUIPMENT: [EquipmentSlot; 4] = [
    EquipmentSlot::Head,
    EquipmentSlot::Chest,
    EquipmentSlot::Legs,
    EquipmentSlot::Feet,
];
pub const CRAFT_INPUT_START: usize = 1;
pub const CRAFT_OUTPUT: usize = 0;
pub const OFFHAND: usize = 45;

/// A vanilla `Inventory` index (hotbar 0-8, main 9-35, armor feet to head
/// 36-39, offhand 40) as its `InventoryMenu` slot.
pub fn menu_slot_for_inventory_index(index: u32) -> Option<usize> {
    let index = index as usize;
    Some(match index {
        0..=8 => HOTBAR_START + index,
        9..=35 => index,
        36..=39 => ARMOR_START + (39 - index),
        40 => OFFHAND,
        _ => return None,
    })
}

pub struct Inventory {
    slots: Vec<ItemStack>,
    /// Vanilla `AbstractContainerMenu.lastSlots` of the inventory menu: each
    /// slot as its listener, the creative screen, was last told of it.
    last_slots: Vec<ItemStack>,
}

impl Inventory {
    pub fn new() -> Self {
        Self {
            slots: vec![ItemStack::Empty; PLAYER_SLOTS],
            last_slots: vec![ItemStack::Empty; PLAYER_SLOTS],
        }
    }

    /// Vanilla `broadcastChanges` for the slot listener: the slots that
    /// differ from what it was last told, in order, which it now knows.
    pub fn take_changed_slots(&mut self) -> Vec<(u16, ItemStack)> {
        let mut changed = Vec::new();
        for (index, (slot, last)) in self.slots.iter().zip(&mut self.last_slots).enumerate() {
            if slot != last {
                last.clone_from(slot);
                changed.push((index as u16, slot.clone()));
            }
        }
        changed
    }

    /// The listener has been told of `index` as it now is.
    pub fn mark_slot_told(&mut self, index: usize) {
        if let (Some(slot), Some(last)) = (self.slots.get(index), self.last_slots.get_mut(index)) {
            last.clone_from(slot);
        }
    }

    pub fn set_contents(&mut self, items: Vec<ItemStack>) {
        self.slots = items;
        self.slots.resize(PLAYER_SLOTS, ItemStack::Empty);
    }

    pub fn set_slot(&mut self, index: usize, item: ItemStack) {
        if index < self.slots.len() {
            self.slots[index] = item;
        }
    }

    pub fn slot(&self, index: usize) -> &ItemStack {
        self.slots.get(index).unwrap_or(&ItemStack::Empty)
    }

    pub fn slots(&self) -> &[ItemStack] {
        &self.slots
    }

    pub fn main_slots(&self) -> &[ItemStack] {
        &self.slots[MAIN_START..MAIN_END]
    }

    pub fn hotbar_slots(&self) -> &[ItemStack] {
        &self.slots[HOTBAR_START..HOTBAR_END]
    }

    pub fn armor_slots(&self) -> &[ItemStack] {
        &self.slots[ARMOR_START..ARMOR_END]
    }

    pub fn craft_output(&self) -> &ItemStack {
        self.slot(CRAFT_OUTPUT)
    }

    /// The `canEntityWalkOnPowderSnow` check: leather boots in the feet slot.
    pub fn wears_leather_boots(&self) -> bool {
        matches!(
            self.slot(ARMOR_END - 1),
            ItemStack::Present(data) if data.kind == ItemKind::LeatherBoots
        )
    }

    /// Vanilla `Player.getProjectile`'s search for a bow's ammo: an arrow in
    /// the hands or anywhere in the inventory.
    pub fn has_arrows(&self, item_tags: &crate::recipe::ItemTags) -> bool {
        self.main_slots()
            .iter()
            .chain(self.hotbar_slots())
            .chain(self.armor_slots())
            .chain([self.offhand()])
            .filter_map(ItemStack::as_present)
            .any(|stack| item_tags.is_tagged("arrows", stack.kind))
    }

    pub fn offhand(&self) -> &ItemStack {
        self.slot(OFFHAND)
    }

    /// The non-empty stack in the selected hotbar slot.
    pub fn held_stack(&self, selected: u8) -> Option<&ItemStackData> {
        self.hotbar_slots()
            .get(selected as usize)
            .and_then(non_empty)
    }

    /// The non-empty main-hand then offhand stacks.
    pub fn hand_stacks(&self, selected: u8) -> [Option<&ItemStackData>; 2] {
        [self.held_stack(selected), non_empty(self.offhand())]
    }

    /// The non-empty stack the player has in `slot`; a player's body and
    /// saddle slots are always empty.
    pub fn equipped(&self, slot: EquipmentSlot, selected: u8) -> Option<&ItemStackData> {
        let [main, off] = self.hand_stacks(selected);
        match slot {
            EquipmentSlot::Mainhand => main,
            EquipmentSlot::Offhand => off,
            EquipmentSlot::Body | EquipmentSlot::Saddle => None,
            armor => ARMOR_EQUIPMENT
                .iter()
                .position(|&s| s == armor)
                .and_then(|i| non_empty(&self.armor_slots()[i])),
        }
    }

    /// `ItemStack.consume(1, player)` on a hand's stack.
    pub fn consume_from_hand(&mut self, selected: u8, offhand: bool) {
        let index = if offhand {
            OFFHAND
        } else {
            selected_index(selected)
        };
        self.take_from(index, false);
    }

    /// Remove one item (or the whole stack) from the selected hotbar slot,
    /// vanilla `Inventory.removeFromSelected`. Returns whether anything was
    /// removed; the server spawns the dropped item entity.
    pub fn remove_from_selected(&mut self, selected: u8, whole_stack: bool) -> bool {
        self.take_from(selected_index(selected), whole_stack)
    }

    /// Takes one item, or the whole stack, from slot `index`; whether it
    /// held any.
    fn take_from(&mut self, index: usize, whole_stack: bool) -> bool {
        match &mut self.slots[index] {
            ItemStack::Present(data) if data.count > 0 => {
                if whole_stack || data.count == 1 {
                    self.slots[index] = ItemStack::Empty;
                } else {
                    data.count -= 1;
                }
                true
            }
            _ => false,
        }
    }
}

/// The slot index of hotbar slot `selected`.
fn selected_index(selected: u8) -> usize {
    HOTBAR_START + (selected as usize).min(8)
}

/// The stack unless it's empty (vanilla `ItemStack.isEmpty`).
pub(crate) fn non_empty(stack: &ItemStack) -> Option<&ItemStackData> {
    stack.as_present().filter(|data| !data.is_empty())
}

/// Vanilla `Item.canFitInsideContainerItems`: false only for shulker boxes.
pub fn can_fit_inside_container_items(kind: ItemKind) -> bool {
    !pomme_registry::tags::items::SHULKER_BOXES.contains(&kind)
}

/// A stack as an entity holds it for drawing, or `None` for an empty hand.
pub fn held_stack(stack: &ItemStack) -> Option<ItemStackData> {
    non_empty(stack).cloned()
}

pub fn item_resource_name(kind: ItemKind) -> String {
    kind.to_string()
        .strip_prefix("minecraft:")
        .unwrap_or("air")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any `#arrows` item, in any slot but the crafting grid, is a bow's ammo.
    #[test]
    fn a_bow_finds_arrows_anywhere_in_the_inventory() {
        use pomme_registry::builtin::ItemKind as I;
        let tags = crate::recipe::ItemTags::default();
        let with = |slot, kind| {
            let mut inventory = Inventory::new();
            inventory.set_slot(slot, ItemStack::new(kind, 1));
            inventory.has_arrows(&tags)
        };
        assert!(!Inventory::new().has_arrows(&tags));
        assert!(with(MAIN_START, I::Arrow));
        assert!(with(HOTBAR_START, I::TippedArrow));
        assert!(with(OFFHAND, I::SpectralArrow));
        assert!(with(ARMOR_START, I::Arrow));
        assert!(!with(MAIN_START, I::FireworkRocket));
        assert!(!with(1, I::Arrow));
    }

    /// `ItemStack.consume(1, player)`: a hand loses one item, and its stack
    /// when that was the last.
    #[test]
    fn consuming_from_a_hand_takes_one_item() {
        use pomme_registry::builtin::ItemKind as I;
        let mut inventory = Inventory::new();
        inventory.set_slot(HOTBAR_START + 2, ItemStack::new(I::Coal, 2));
        inventory.set_slot(OFFHAND, ItemStack::new(I::Charcoal, 1));
        inventory.consume_from_hand(2, false);
        assert_eq!(inventory.held_stack(2).map(|s| s.count), Some(1));
        inventory.consume_from_hand(2, false);
        assert!(inventory.held_stack(2).is_none());
        inventory.consume_from_hand(2, true);
        assert!(inventory.offhand().as_present().is_none());
    }

    #[test]
    fn the_listener_hears_of_each_changed_slot_once() {
        let mut inventory = Inventory::new();
        assert!(inventory.take_changed_slots().is_empty());

        let dirt = ItemStack::new(pomme_registry::builtin::ItemKind::Dirt, 3);
        inventory.set_slot(40, dirt.clone());
        inventory.set_slot(36, dirt.clone());
        // Lowest slot first, then nothing until one changes again.
        assert_eq!(
            inventory.take_changed_slots(),
            [(36, dirt.clone()), (40, dirt.clone())]
        );
        assert!(inventory.take_changed_slots().is_empty());

        // A slot it was told of some other way isn't sent again.
        inventory.set_slot(37, dirt);
        inventory.mark_slot_told(37);
        assert!(inventory.take_changed_slots().is_empty());
    }

    #[test]
    fn inventory_indices_map_to_inventory_menu_slots() {
        // Vanilla `InventoryMenu`: armor head..feet at 5..8, hotbar last.
        let mapped = |i| menu_slot_for_inventory_index(i);
        assert_eq!(mapped(0), Some(HOTBAR_START));
        assert_eq!(mapped(8), Some(HOTBAR_END - 1));
        assert_eq!(mapped(9), Some(MAIN_START));
        assert_eq!(mapped(35), Some(MAIN_END - 1));
        assert_eq!(mapped(36), Some(ARMOR_END - 1));
        assert_eq!(mapped(39), Some(ARMOR_START));
        assert_eq!(mapped(40), Some(OFFHAND));
        assert_eq!(mapped(41), None);
    }
}
