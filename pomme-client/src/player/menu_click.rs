//! Client-side prediction of survival container clicks: a port of vanilla
//! `AbstractContainerMenu.doClick` for the menus we open (player inventory,
//! crafting table, furnace, chests). The server stays authoritative and
//! reconciles, so a wrong prediction only causes a self-correcting glitch,
//! never item dup/loss.

use pomme_item::components::{
    BundleContents, Dye, EquipmentSlot, Equippable, ProvidesBannerPatterns,
};
use pomme_item::defaults::ItemKindExt;
use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::{DataComponentKind, ItemKind};
use pomme_registry::tags::items::{BANNERS, LOOM_DYES, LOOM_PATTERNS};

use crate::player::click::{
    ClickOperation, PickupAllClick, PickupClick, QuickCraftKind, QuickMoveClick, ThrowClick,
};
use crate::player::inventory::{
    ARMOR_END, ARMOR_EQUIPMENT, ARMOR_START, CRAFT_INPUT_START, CRAFT_OUTPUT, MAIN_START, OFFHAND,
};
use crate::recipe::RecipeBookState;
use crate::ui::merchant::MerchantState;

/// `LoomMenu`'s slots.
const LOOM_BANNER_SLOT: usize = 0;
const LOOM_DYE_SLOT: usize = 1;
const LOOM_PATTERN_SLOT: usize = 2;
pub const LOOM_RESULT_SLOT: usize = 3;

/// A menu's slots, in menu order.
type Menu = Vec<ItemStack>;

/// The crafting table's grid slots.
const TABLE_GRID: std::ops::Range<usize> = 1..10;

const BREWING_INPUT: &str = "minecraft:brewing_input";
const BREWING_REAGENT: &str = "minecraft:brewing_reagent";
/// `SmithingMenu`'s input slots' `RecipePropertySet`s: template, base,
/// addition.
const SMITHING_INPUTS: [&str; 3] = [
    "minecraft:smithing_template",
    "minecraft:smithing_base",
    "minecraft:smithing_addition",
];
/// `SmithingMenu.RESULT_SLOT`.
const SMITHING_RESULT_SLOT: usize = 3;
/// `StonecutterMenu.RESULT_SLOT`.
const STONECUTTER_RESULT_SLOT: usize = 1;
/// `CartographyTableMenu.MAP_SLOT`, `ADDITIONAL_SLOT` and `RESULT_SLOT`.
pub const CARTOGRAPHY_MAP_SLOT: usize = 0;
pub const CARTOGRAPHY_ADDITIONAL_SLOT: usize = 1;
pub const CARTOGRAPHY_RESULT_SLOT: usize = 2;
const BEACON_PAYMENT_SLOT: usize = 0;
/// `MerchantMenu.RESULT_SLOT`.
const MERCHANT_RESULT_SLOT: usize = 2;
const BREWING_POTION_INPUTS: &str = "minecraft:brewing_potion_inputs";
const BREWING_FUEL: &str = "minecraft:brewing_fuel";

const BREWING_INGREDIENT_SLOT: usize = crate::ui::brewing_stand::SLOT_INGREDIENT as usize;
const BREWING_FUEL_SLOT: usize = crate::ui::brewing_stand::SLOT_FUEL as usize;

/// 26.2's reagents: every ingredient `PotionBrewing.addVanillaMixes` adds,
/// which the client builds itself (`PotionBrewing.bootstrap`).
const REAGENTS_26_2: [ItemKind; 21] = [
    ItemKind::Gunpowder,
    ItemKind::DragonBreath,
    ItemKind::GlowstoneDust,
    ItemKind::Redstone,
    ItemKind::NetherWart,
    ItemKind::BreezeRod,
    ItemKind::SlimeBlock,
    ItemKind::Stone,
    ItemKind::Cobweb,
    ItemKind::GoldenCarrot,
    ItemKind::FermentedSpiderEye,
    ItemKind::MagmaCream,
    ItemKind::RabbitFoot,
    ItemKind::TurtleHelmet,
    ItemKind::Sugar,
    ItemKind::Pufferfish,
    ItemKind::GlisteringMelonSlice,
    ItemKind::SpiderEye,
    ItemKind::GhastTear,
    ItemKind::BlazePowder,
    ItemKind::PhantomMembrane,
];

/// The reagents 1.21 (protocol 767) added with its mixes.
// TODO: 1.20.5 had them behind the `update_1_21` feature flag, which isn't
// tracked, so they're treated as absent there.
const REAGENTS_SINCE_1_21: [ItemKind; 4] = [
    ItemKind::BreezeRod,
    ItemKind::SlimeBlock,
    ItemKind::Stone,
    ItemKind::Cobweb,
];

/// Vanilla `BrewingStandMenu`'s `mayPlace` for slot `s`. 26.3 reads the
/// synced `brewing_input` and `brewing_reagent` property sets, which older
/// versions don't have.
fn brewing_may_place(recipes: &RecipeBookState, s: usize, item: &ItemStackData) -> bool {
    let id = item.kind as u32;
    let sets = &recipes.data.item_sets;
    let reagents = sets.get(BREWING_REAGENT);
    let in_tag = |tag| {
        recipes
            .item_tags()
            .get(tag)
            .is_some_and(|t| t.contains(&id))
    };
    match s {
        // `PotionIngredient.isPotionInput`; 26.2's `PotionSlot.mayPlaceItem`.
        0..BREWING_INGREDIENT_SLOT => match sets.get(BREWING_INPUT) {
            Some(set) => set.contains(&id) || in_tag(BREWING_POTION_INPUTS),
            None => matches!(
                item.kind,
                ItemKind::Potion
                    | ItemKind::SplashPotion
                    | ItemKind::LingeringPotion
                    | ItemKind::GlassBottle
            ),
        },
        // `IngredientsSlot`.
        BREWING_INGREDIENT_SLOT => match reagents {
            Some(set) => set.contains(&id),
            None => {
                REAGENTS_26_2.contains(&item.kind)
                    && (crate::version::session_protocol() >= 767
                        || !REAGENTS_SINCE_1_21.contains(&item.kind))
            }
        },
        // `FuelSlot`: 26.3's `brewing_fuel` component, which only blaze
        // powder has by default; before, the item tag, or blaze powder alone
        // on a server that sends no such tag.
        // TODO: read a stack's own `brewing_fuel`; only the item's default
        // is seen.
        BREWING_FUEL_SLOT => match reagents {
            Some(_) => item.kind == ItemKind::BlazePowder,
            None => recipes
                .item_tags()
                .get(BREWING_FUEL)
                .map_or(item.kind == ItemKind::BlazePowder, |t| t.contains(&id)),
        },
        _ => true,
    }
}

/// Vanilla `BrewingStandMenu.quickMoveStack` for a player slot, whose route
/// depends on what the item may go in; `false` where it returns `EMPTY`,
/// which ends the click.
fn brewing_quick_move_from_player(kind: ContainerKind, menu: &mut Menu, s: usize) -> bool {
    let Some(ItemStack::Present(clicked)) = menu.get(s).cloned() else {
        return false;
    };
    let may_place = |slot| kind.may_place(slot, &clicked);
    let mut move_to = |range| move_item_stack_to(kind, menu, s, range, false);
    let one = |slot: usize| slot..slot + 1;
    let main_start = kind.inv_start();
    let hotbar_start = usize::from(kind.hotbar_menu_slot(0));
    let stop = if may_place(BREWING_FUEL_SLOT) {
        move_to(one(BREWING_FUEL_SLOT))
            || may_place(BREWING_INGREDIENT_SLOT) && !move_to(one(BREWING_INGREDIENT_SLOT))
    } else if may_place(BREWING_INGREDIENT_SLOT) {
        !move_to(one(BREWING_INGREDIENT_SLOT))
    } else if may_place(0) {
        !move_to(0..BREWING_INGREDIENT_SLOT)
    } else if s < hotbar_start {
        !move_to(hotbar_start..kind.inv_end())
    } else {
        !move_to(main_start..hotbar_start)
    };
    !stop
}

/// Which container menu a click applies to. `Furnace` covers the furnace,
/// blast furnace, and smoker menus, which share the same slot structure;
/// `Chest` covers every generic 9xN menu (chests, ender chests, barrels, ...).
/// `Crafter` carries the disabled grid slots as a bitmask (bit `i` = slot `i`),
/// which gate placement there. `BrewingStand` carries the synced recipe
/// property sets and item tags its slots read, or `None` in a kind only used
/// for its slot layout.
#[derive(Clone, Copy)]
pub enum ContainerKind<'a> {
    Player,
    CraftingTable,
    Furnace,
    Chest {
        rows: u8,
    },
    ShulkerBox,
    Anvil,
    Enchantment,
    Hopper,
    Dispenser,
    BrewingStand(Option<&'a RecipeBookState>),
    Crafter {
        disabled: u16,
    },
    /// The synced recipe property sets its input slots test against, or
    /// `None` in a kind only used for its slot layout.
    Smithing(Option<&'a RecipeBookState>),
    /// The synced stonecutter recipes its input slot's quick moves test
    /// against, or `None` in a kind only used for its slot layout.
    Stonecutter(Option<&'a RecipeBookState>),
    /// The loom: banner, dye, pattern item, result, then the inventory.
    Loom,
    /// The trading menu: two payments, the result, then the inventory.
    Merchant,
    CartographyTable,
    /// The synced item tags its payment slot tests against, or `None` in a
    /// kind only used for its slot layout.
    Beacon(Option<&'a RecipeBookState>),
}

impl ContainerKind<'_> {
    pub fn slot_count(self) -> usize {
        match self {
            Self::Player | Self::CraftingTable => 46,
            Self::Furnace | Self::Anvil | Self::CartographyTable => 39,
            Self::Chest { rows } => rows as usize * 9 + 36,
            Self::ShulkerBox => 63,
            Self::Enchantment => 38,
            Self::Hopper | Self::BrewingStand(_) => 41,
            Self::Dispenser => 45,
            Self::Crafter { .. } => 46,
            Self::Smithing(_) => 40,
            Self::Stonecutter(_) => 38,
            Self::Loom => 40,
            Self::Merchant => 39,
            Self::Beacon(_) => 37,
        }
    }

    /// First menu slot backed by the player inventory; menu slot `i` maps to
    /// player inventory slot `i - inv_start() + 9` from here on.
    pub fn inv_start(self) -> usize {
        match self {
            Self::Player | Self::CraftingTable => 10,
            Self::Furnace | Self::Anvil | Self::CartographyTable => 3,
            Self::Chest { rows } => rows as usize * 9,
            Self::ShulkerBox => 27,
            Self::Enchantment => 2,
            Self::Hopper | Self::BrewingStand(_) => 5,
            Self::Dispenser | Self::Crafter { .. } => 9,
            Self::Smithing(_) => 4,
            Self::Stonecutter(_) => 2,
            Self::Loom => 4,
            Self::Merchant => 3,
            Self::Beacon(_) => 1,
        }
    }

    /// End (exclusive) of the player-inventory slots. Only the crafter puts a
    /// slot after them, its result.
    pub fn inv_end(self) -> usize {
        self.inv_start() + 36
    }

    /// Vanilla `canTakeItemForPickAll` (`InventoryMenu`, `CraftingMenu`,
    /// `StonecutterMenu`, `CartographyTableMenu`): a result is never gathered,
    /// so a double click on it is two plain clicks. `MerchantMenu` gathers from
    /// no slot.
    // TODO: `SmithingMenu` excludes its result too.
    pub fn can_take_for_pick_all(self, slot: u16) -> bool {
        !(matches!(self, Self::Player | Self::CraftingTable) && slot == 0
            || matches!(self, Self::Stonecutter(_)) && usize::from(slot) == STONECUTTER_RESULT_SLOT
            || matches!(self, Self::CartographyTable)
                && usize::from(slot) == CARTOGRAPHY_RESULT_SLOT
            || matches!(self, Self::Merchant))
    }

    /// The result slot a double click never gathers from, if this menu has
    /// one. Vanilla excludes the crafting result (`canTakeItemForPickAll`)
    /// but not the anvil result; we skip that one too since its take costs
    /// (XP and materials) aren't modeled here, which leaves its clicks
    /// unpredicted. The crafter's result (`NonInteractiveResultSlot`) ignores
    /// every click, so nothing changes there either. The furnace result slot
    /// is none of these: taking from it is a plain pickup. Nor is the
    /// merchant's, the loom's or the cartography table's, which
    /// `computed_result_click` predicts.
    fn crafting_result_slot(self) -> Option<usize> {
        match self {
            Self::Player | Self::CraftingTable => Some(0),
            Self::Anvil => Some(2),
            Self::Smithing(_) => Some(SMITHING_RESULT_SLOT),
            Self::Stonecutter(_) => Some(STONECUTTER_RESULT_SLOT),
            Self::Crafter { .. } => Some(45),
            Self::Furnace
            | Self::Merchant
            | Self::CartographyTable
            | Self::Loom
            | Self::Chest { .. }
            | Self::ShulkerBox
            | Self::Enchantment
            | Self::Hopper
            | Self::Dispenser
            | Self::BrewingStand(_)
            | Self::Beacon(_) => None,
        }
    }

    /// The grid a `ResultSlot` crafts from, in the menus whose slot 0 is one.
    fn crafting_grid(self) -> Option<std::ops::Range<usize>> {
        match self {
            Self::Player => Some(CRAFT_INPUT_START..ARMOR_START),
            Self::CraftingTable => Some(TABLE_GRID),
            _ => None,
        }
    }

    /// Whether slot `s` is a `ResultSlot`, which gives up its whole stack
    /// whatever amount is asked for (`ResultContainer.removeItem`).
    fn is_crafted_result(self, s: usize) -> bool {
        s == CRAFT_OUTPUT && self.crafting_grid().is_some()
    }

    /// Menu slot holding hotbar index `i` (0-8), the SWAP click target.
    pub fn hotbar_menu_slot(self, i: u8) -> u16 {
        match self {
            // The player menu's offhand slot sits after the hotbar.
            Self::Player => 36 + i as u16,
            _ => (self.inv_start() + 27) as u16 + i as u16,
        }
    }

    /// The offhand's menu slot, only present in the player menu. Other menus
    /// reach the offhand through the player inventory directly, which slot
    /// prediction can't see.
    pub fn offhand_menu_slot(self) -> Option<u16> {
        matches!(self, Self::Player).then_some(45)
    }

    /// A crafter grid slot that's turned off.
    pub fn crafter_slot_disabled(self, s: usize) -> bool {
        matches!(self, Self::Crafter { disabled } if disabled & 1 << s != 0)
    }

    /// The menu slot a SWAP's button reaches (`Inventory.getItem(buttonNum)`):
    /// hotbar 0-8, or 40 for the offhand.
    pub fn swap_target_slot(self, button: u8) -> Option<u16> {
        match button {
            i @ 0..=8 => Some(self.hotbar_menu_slot(i)),
            40 => self.offhand_menu_slot(),
            _ => None,
        }
    }

    /// How many of `item` slot `s` holds (vanilla
    /// `Slot.getMaxStackSize(stack)`): the item's own maximum, but one in
    /// the player's armor slots, the enchanting item slot and the brewing
    /// stand's bottle slots.
    fn max_stack_size(self, s: usize, item: &ItemStackData) -> i32 {
        match (self, s) {
            (Self::Player, ARMOR_START..ARMOR_END)
            | (Self::Beacon(_), BEACON_PAYMENT_SLOT)
            | (Self::Enchantment, 0)
            | (Self::BrewingStand(_), 0..BREWING_INGREDIENT_SLOT) => 1,
            _ => item.kind.max_stack_size(),
        }
    }

    /// `slots` as this menu's, padded or cut to its slot count.
    fn build_menu(self, slots: &[ItemStack]) -> Menu {
        let mut menu = slots.to_vec();
        menu.resize(self.slot_count(), ItemStack::Empty);
        menu
    }

    /// Whether `item` may be placed into slot `s` (vanilla `mayPlace`): result
    /// slots never, player armor slots only their matching equipment, shulker
    /// contents no shulker boxes, the lapis slot only lapis, the brewing
    /// stand's by [`brewing_may_place`], disabled crafter slots nothing,
    /// everything else yes. The furnace fuel slot accepts anything here: fuel
    /// values live server-side, so the server reconciles bad placements.
    fn may_place(self, s: usize, item: &ItemStackData) -> bool {
        match (self, s) {
            (Self::Player | Self::CraftingTable, 0) => false,
            (Self::Furnace | Self::Anvil, 2) => false,
            (Self::BrewingStand(Some(recipes)), 0..=BREWING_FUEL_SLOT) => {
                brewing_may_place(recipes, s, item)
            }
            (Self::Crafter { .. }, 0..=8) => !self.crafter_slot_disabled(s),
            (Self::Crafter { .. }, 45) => false,
            (Self::Smithing(recipes), 0..SMITHING_RESULT_SLOT) => {
                smithing_accepts(recipes, s, item)
            }
            (Self::Smithing(_), SMITHING_RESULT_SLOT) => false,
            (Self::Stonecutter(_), STONECUTTER_RESULT_SLOT) => false,
            (Self::Loom, LOOM_BANNER_SLOT..LOOM_RESULT_SLOT) => loom_input(item) == Some(s),
            (Self::Loom, LOOM_RESULT_SLOT) => false,
            (Self::Merchant, MERCHANT_RESULT_SLOT) => false,
            (Self::CartographyTable, CARTOGRAPHY_MAP_SLOT) => cartography_map(item),
            (Self::CartographyTable, CARTOGRAPHY_ADDITIONAL_SLOT) => {
                cartography_additional(item.kind)
            }
            (Self::CartographyTable, CARTOGRAPHY_RESULT_SLOT) => false,
            (Self::Beacon(recipes), BEACON_PAYMENT_SLOT) => beacon_accepts(recipes, item),
            (Self::Player, ARMOR_START..ARMOR_END) => {
                worn_slot(item) == Some(ARMOR_EQUIPMENT[s - ARMOR_START])
            }
            (Self::ShulkerBox, 0..=26) => {
                crate::player::inventory::can_fit_inside_container_items(item.kind)
            }
            (Self::Enchantment, 1) => item.kind == ItemKind::LapisLazuli,
            _ => true,
        }
    }

    /// Vanilla `Slot.allowModification`: `mayPickup && mayPlace(getItem())`.
    // TODO: `mayPickup` (binding-cursed armor outside creative) isn't modelled.
    fn allow_modification(self, s: usize, item: &ItemStackData) -> bool {
        self.may_place(s, item)
    }
}

/// A bundle click's local side: the hovered bundle's selection going in, and
/// the `BundleItem` sound and selection reset coming out.
#[derive(Default)]
pub struct BundleClick {
    /// The hovered bundle's slot and selected entry; cleared when the click
    /// resets it (`removeOne`, `toggleSelectedItem(-1)`).
    pub selection: Option<(u16, i32)>,
    /// The slot a creative quick-move or swap clicked, whose bundle vanilla
    /// `BundleMouseActions.onSlotClicked` unselects before the click.
    pub unselected: Option<u16>,
    pub sound: Option<crate::ui::bundle::Sound>,
}

/// Whether vanilla `doClick` drops an item for `op` (`player.drop`): a click
/// outside the menu with a stack carried, or a throw from a filled slot with
/// none carried. The client's `LivingEntity.drop` swings the arm for it.
// TODO: a number-key swap whose stack overflows the target slot and the
// inventory drops the rest too.
pub fn drops_item(slots: &[ItemStack], cursor: &ItemStack, op: &ClickOperation) -> bool {
    match op {
        ClickOperation::Pickup(
            PickupClick::Left { slot: None } | PickupClick::Right { slot: None },
        ) => cursor.is_present(),
        ClickOperation::Throw(ThrowClick::Single { slot } | ThrowClick::All { slot }) => {
            cursor.is_empty()
                && slots
                    .get(usize::from(*slot))
                    .is_some_and(ItemStack::is_present)
        }
        _ => false,
    }
}

/// Predict a non-drag click against the given menu slots, returning the
/// changed slots (the caller applies them). Returns empty for ops we don't
/// predict, leaving those server-authoritative.
pub fn apply_click(
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor: &mut ItemStack,
    op: &ClickOperation,
    creative: bool,
    bundle: &mut BundleClick,
) -> Vec<(u16, ItemStack)> {
    let clicked = op.slot_num().map(usize::from);
    let grid = kind.crafting_grid();
    // The anvil's result costs XP and materials; leave it to the server.
    if grid.is_none() && clicked.is_some() && clicked == kind.crafting_result_slot() {
        return Vec::new();
    }
    // Vanilla routes a player-slot shift-click by whether the item is
    // smeltable or fuel; recipes and fuel values live server-side, so leave
    // those to the server too.
    if matches!(kind, ContainerKind::Furnace)
        && matches!(op, ClickOperation::QuickMove(_))
        && op
            .slot_num()
            .is_some_and(|s| s as usize >= kind.inv_start())
    {
        return Vec::new();
    }
    if matches!(kind, ContainerKind::CartographyTable)
        && let Some(changed) =
            computed_result_click(kind, &mut CartographyResult, slots, cursor, op)
    {
        return changed;
    }
    let mut menu = kind.build_menu(slots);
    apply_op(kind, &mut menu, cursor, op, creative, bundle);
    // Every way a click takes from a `ResultSlot` ends in its `onTake`.
    let count = |slots: &[ItemStack]| slots.get(CRAFT_OUTPUT).map_or(0, ItemStack::count);
    if let Some(grid) = grid
        && clicked == Some(CRAFT_OUTPUT)
        && count(&menu) < count(slots)
    {
        take_crafted_result(&mut menu, grid);
    }

    changed_slots(slots, &menu)
}

/// Vanilla `handleContainerInput`'s diff: each slot of `before` whose
/// stack differs in `after`, with its new stack. Slots past `after` (the
/// crafter result) are left as they are.
pub fn changed_slots(before: &[ItemStack], after: &[ItemStack]) -> Vec<(u16, ItemStack)> {
    before
        .iter()
        .zip(after)
        .enumerate()
        .filter(|(_, (old, new))| old != new)
        .map(|(i, (_, new))| (i as u16, new.clone()))
        .collect()
}

/// A click's changed slots in the order vanilla writes them: it puts them in
/// an `Int2ObjectOpenHashMap` by ascending slot, and the packet goes out in
/// that map's iteration order, slot 0 first and then its table from the end.
pub fn in_sent_order(mut changed: Vec<(u16, ItemStack)>) -> Vec<(u16, ItemStack)> {
    type Table = Vec<Option<(u16, ItemStack)>>;
    /// `HashCommon.mix`, then fastutil's linear probe.
    fn place(table: &mut Table, entry: (u16, ItemStack)) {
        let mask = table.len() - 1;
        let hash = u32::from(entry.0).wrapping_mul(0x9E37_79B9);
        let mut at = (hash ^ (hash >> 16)) as usize & mask;
        while table[at].is_some() {
            at = (at + 1) & mask;
        }
        table[at] = Some(entry);
    }

    changed.sort_by_key(|(slot, _)| *slot);
    let mut zero = None;
    // The default map: a table of 32, three quarters full at most.
    let mut table: Table = vec![None; 32];
    for (held, entry) in changed.into_iter().enumerate() {
        if entry.0 == 0 {
            zero = Some(entry);
        } else {
            place(&mut table, entry);
        }
        if held >= table.len() * 3 / 4 {
            // `rehash(arraySize(size + 1, 0.75))`, old entries from the end.
            let len = ((held + 2) * 4).div_ceil(3).next_power_of_two();
            let old = std::mem::replace(&mut table, vec![None; len]);
            for entry in old.into_iter().rev().flatten() {
                place(&mut table, entry);
            }
        }
    }
    zero.into_iter()
        .chain(table.into_iter().rev().flatten())
        .collect()
}

/// Distribute the carried stack across the dragged slots (left = even split,
/// right = one each), matching vanilla quick-craft. Returns each covered slot's
/// resulting stack and the remainder left on the cursor. Read-only: used for
/// both the live preview and the release commit.
pub fn drag_distribution(
    container: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    kind: &QuickCraftKind,
    covered: &[u16],
) -> (Vec<(u16, ItemStack)>, ItemStack) {
    let ItemStack::Present(carried) = cursor else {
        return (Vec::new(), cursor.clone());
    };
    let eligible: Vec<u16> = covered
        .iter()
        .copied()
        .filter(|&s| drag_slot_eligible(container, slots, cursor, s))
        .collect();
    let n = eligible.len() as i32;
    if n == 0 {
        return (Vec::new(), cursor.clone());
    }
    let place = match kind {
        QuickCraftKind::Left => carried.count / n,
        QuickCraftKind::Right => 1,
    };
    let mut remaining = carried.count;
    let mut changed = Vec::new();
    for &s in &eligible {
        let it = slots.get(s as usize).unwrap_or(&ItemStack::Empty);
        let existing = if same_item(cursor, it) { it.count() } else { 0 };
        let new_count = (place + existing).min(container.max_stack_size(s as usize, carried));
        remaining -= new_count - existing;
        let mut stack = carried.clone();
        stack.count = new_count;
        changed.push((s, ItemStack::Present(stack)));
    }
    (changed, with_count(carried.clone(), remaining))
}

/// A drag can cover a slot only if the item may go there (vanilla gates
/// quick-craft slots on `mayPlace`) and it's empty or holds the same item as
/// the carried stack.
pub fn drag_slot_eligible(
    container: ContainerKind,
    slots: &[ItemStack],
    cursor: &ItemStack,
    slot: u16,
) -> bool {
    let ItemStack::Present(carried) = cursor else {
        return false;
    };
    if !container.may_place(slot as usize, carried) {
        return false;
    }
    let it = slots.get(slot as usize).unwrap_or(&ItemStack::Empty);
    it.is_empty() || same_item(cursor, it)
}

fn apply_op(
    kind: ContainerKind,
    menu: &mut Menu,
    cursor: &mut ItemStack,
    op: &ClickOperation,
    creative: bool,
    bundle: &mut BundleClick,
) {
    match op {
        ClickOperation::Pickup(p) => match p {
            PickupClick::Left { slot: Some(s) } => {
                pickup_click(kind, menu, cursor, *s as usize, true, bundle)
            }
            PickupClick::Right { slot: Some(s) } => {
                pickup_click(kind, menu, cursor, *s as usize, false, bundle)
            }
            PickupClick::Left { slot: None } => {
                *cursor = ItemStack::Empty; // drop whole
            }
            PickupClick::Right { slot: None } => shrink(cursor, 1),
        },
        ClickOperation::QuickMove(q) => {
            let s = match q {
                QuickMoveClick::Left { slot } | QuickMoveClick::Right { slot } => *slot as usize,
            };
            quick_move(kind, menu, s);
        }
        ClickOperation::PickupAll(PickupAllClick { slot }) => {
            pickup_all(kind, menu, cursor, *slot as usize)
        }
        ClickOperation::Swap(s) => {
            // Unmappable target (offhand outside the player menu): leave the
            // swap to the server.
            let Some(target) = kind.swap_target_slot(s.target_slot) else {
                return;
            };
            swap_click(kind, menu, s.source_slot as usize, target.into());
        }
        ClickOperation::Throw(t) => {
            // Vanilla THROW only acts with an empty cursor.
            if cursor.is_present() {
                return;
            }
            match t {
                ThrowClick::Single { slot } if !kind.is_crafted_result(*slot as usize) => {
                    let mut item = take_slot(menu, *slot as usize);
                    shrink(&mut item, 1);
                    put_slot(menu, *slot as usize, item);
                }
                ThrowClick::Single { slot } | ThrowClick::All { slot } => {
                    put_slot(menu, *slot as usize, ItemStack::Empty);
                }
            }
        }
        ClickOperation::Clone(c) => {
            // Vanilla CLONE: creative only, empty cursor, fills to a full
            // stack.
            if creative
                && cursor.is_empty()
                && let Some(ItemStack::Present(d)) = menu.get(c.slot as usize)
            {
                let mut full = d.clone();
                full.count = full.kind.max_stack_size();
                *cursor = ItemStack::Present(full);
                // `CartographyTableMenu`'s result slot's `safeClone`.
                if matches!(kind, ContainerKind::CartographyTable)
                    && usize::from(c.slot) == CARTOGRAPHY_RESULT_SLOT
                {
                    CartographyResult::on_crafted(cursor);
                }
            }
        }
        // Drag is handled at the send site.
        ClickOperation::QuickCraft(_) => {}
    }
}

/// Vanilla `doClick` SWAP: exchange the hovered slot with a hotbar/offhand
/// slot (`held` in vanilla terms), respecting `mayPlace` and slot limits.
fn swap_click(kind: ContainerKind, menu: &mut Menu, source: usize, target: usize) {
    let held = take_slot(menu, target);
    let slot_item = take_slot(menu, source);
    let (new_slot, new_held) = match (held, slot_item) {
        (ItemStack::Empty, ItemStack::Empty) => (ItemStack::Empty, ItemStack::Empty),
        (ItemStack::Empty, item) => (ItemStack::Empty, item),
        (held @ ItemStack::Present(_), slot_item) => {
            let h = held.as_present().unwrap();
            let max = kind.max_stack_size(source, h);
            if !kind.may_place(source, h) {
                (slot_item, held)
            } else if h.count <= max {
                (held, slot_item)
            } else if slot_item.is_empty() {
                // What fits moves; the rest stays held.
                (
                    with_count(h.clone(), max),
                    with_count(h.clone(), h.count - max),
                )
            } else {
                // An occupied slot's overflow is re-added to the inventory
                // server-side; not predicted.
                (slot_item, held)
            }
        }
    };
    put_slot(menu, source, new_slot);
    put_slot(menu, target, new_held);
}

/// Left/right click on a slot, following vanilla `doClick` PICKUP: `primary` is
/// left (whole stack), otherwise right (one / rounded-up half). Respects
/// `may_place` so restricted slots (armor) reject the wrong item.
fn pickup_click(
    kind: ContainerKind,
    menu: &mut Menu,
    cursor: &mut ItemStack,
    s: usize,
    primary: bool,
    bundle: &mut BundleClick,
) {
    let mut slot_item = take_slot(menu, s);
    let mut carried = std::mem::take(cursor);
    // Vanilla `tryItemClickBehaviourOverride`: the carried stack first.
    let overridden = stacked_on_other(kind, s, &mut carried, &mut slot_item, primary, bundle)
        || other_stacked_on_me(kind, s, &mut slot_item, &mut carried, primary, bundle);
    if overridden {
        put_slot(menu, s, slot_item);
        *cursor = carried;
        return;
    }
    if slot_item.is_empty() {
        let can_place = carried.as_present().is_some_and(|c| kind.may_place(s, c));
        if can_place {
            let amount = if primary { carried.count() } else { 1 };
            safe_insert(kind, s, &mut slot_item, &mut carried, amount);
        }
    } else if carried.is_empty() {
        let total = slot_item.count();
        let whole = primary || kind.is_crafted_result(s);
        let amount = if whole { total } else { (total + 1) / 2 };
        carried = slot_item.split(amount as u32);
    } else if carried.as_present().is_some_and(|c| kind.may_place(s, c)) {
        if same_item(&carried, &slot_item) {
            let amount = if primary { carried.count() } else { 1 };
            safe_insert(kind, s, &mut slot_item, &mut carried, amount);
        } else if carried
            .as_present()
            .is_some_and(|c| c.count <= kind.max_stack_size(s, c))
        {
            // Vanilla swaps only when the carried stack fits the slot's limit.
            std::mem::swap(&mut carried, &mut slot_item);
        }
    } else if same_item(&carried, &slot_item) {
        // Slot won't accept a placement but holds the same item: pull it
        // into hand, all of it or none (`Slot.tryRemove` without
        // `allowModification`).
        let room = carried
            .as_present()
            .map_or(0, |c| c.kind.max_stack_size() - c.count);
        if room >= slot_item.count() {
            merge_into(&mut carried, &mut slot_item);
        }
    }
    put_slot(menu, s, slot_item);
    *cursor = carried;
}

fn bundle_contents(stack: &ItemStack) -> Option<BundleContents> {
    stack
        .as_present()
        .filter(|d| crate::ui::bundle::is_bundle(d))
        .and_then(crate::ui::bundle::contents)
}

/// Vanilla `BundleItem.overrideStackedOnOther`: the carried bundle clicked on
/// a slot. Picking a bundle up cleared its selection, so it removes entry 0.
fn stacked_on_other(
    kind: ContainerKind,
    s: usize,
    carried: &mut ItemStack,
    slot: &mut ItemStack,
    primary: bool,
    bundle: &mut BundleClick,
) -> bool {
    use crate::ui::bundle::{NO_SELECTION, Sound, remove_one, try_insert};
    let Some(mut contents) = bundle_contents(carried) else {
        return false;
    };
    if primary && !slot.is_empty() {
        bundle.sound = Some(Sound::insert(
            try_transfer(kind, s, &mut contents, slot) > 0,
        ));
    } else if !primary && slot.is_empty() {
        if let Some(mut removed) = remove_one(&mut contents, NO_SELECTION) {
            // `Slot.safeInsert`.
            if removed.as_present().is_some_and(|d| kind.may_place(s, d)) {
                let count = removed.count();
                safe_insert(kind, s, slot, &mut removed, count);
            }
            if removed.is_empty() {
                bundle.sound = Some(Sound::RemoveOne);
            } else {
                try_insert(&mut contents, &mut removed);
            }
        }
    } else {
        return false;
    }
    crate::ui::bundle::set_contents(carried, contents);
    true
}

/// Vanilla `BundleItem.overrideOtherStackedOnMe`: the cursor clicked on a
/// bundle in a slot.
fn other_stacked_on_me(
    kind: ContainerKind,
    s: usize,
    slot: &mut ItemStack,
    carried: &mut ItemStack,
    primary: bool,
    bundle: &mut BundleClick,
) -> bool {
    use crate::ui::bundle::{NO_SELECTION, Sound, remove_one, try_insert};
    let Some(mut contents) = bundle_contents(slot) else {
        return false;
    };
    let hovered = bundle.selection.filter(|(slot, _)| usize::from(*slot) == s);
    let allow = slot
        .as_present()
        .is_some_and(|d| kind.allow_modification(s, d));
    let (handled, reset) = if primary && !carried.is_empty() {
        let inserted = allow && try_insert(&mut contents, carried) > 0;
        bundle.sound = Some(Sound::insert(inserted));
        (true, false)
    } else if !primary && carried.is_empty() {
        let selected = hovered.map_or(NO_SELECTION, |(_, selected)| selected);
        let removed = allow.then(|| remove_one(&mut contents, selected)).flatten();
        let reset = removed.is_some();
        if let Some(removed) = removed {
            bundle.sound = Some(Sound::RemoveOne);
            *carried = removed;
        }
        (true, reset)
    } else {
        // Picking the bundle up, or right-clicking it while holding
        // something: `toggleSelectedItem(-1)` and the ordinary click.
        (false, true)
    };
    if reset && hovered.is_some() {
        bundle.selection = None;
    }
    if handled {
        crate::ui::bundle::set_contents(slot, contents);
    }
    handled
}

/// Vanilla `BundleContents.Mutable.tryTransfer` through `Slot.safeTake`.
fn try_transfer(
    kind: ContainerKind,
    s: usize,
    contents: &mut BundleContents,
    slot: &mut ItemStack,
) -> i32 {
    use crate::ui::bundle::{item_weight, max_amount_to_add, try_insert, weight};
    let Some(other) = slot.as_present() else {
        return 0;
    };
    let (Some(current), Some(each)) = (weight(&contents.items), item_weight(other)) else {
        return 0;
    };
    let max_amount = max_amount_to_add(current, each);
    // `Slot.tryRemove`: an unmodifiable slot only gives up its whole stack.
    if !kind.allow_modification(s, other) && max_amount < other.count {
        return 0;
    }
    let take = other.count.min(max_amount);
    if take <= 0 {
        return 0;
    }
    let mut taken = slot.split(take as u32);
    try_insert(contents, &mut taken)
}

/// Vanilla `Item.getCraftingRemainder`: what `Items` gives `craftRemainder`.
fn crafting_remainder(item: ItemKind) -> Option<ItemKind> {
    match item {
        ItemKind::WaterBucket | ItemKind::LavaBucket | ItemKind::MilkBucket => {
            Some(ItemKind::Bucket)
        }
        ItemKind::DragonBreath | ItemKind::HoneyBottle => Some(ItemKind::GlassBottle),
        _ => None,
    }
}

/// Vanilla `ResultSlot.onTake` as the client runs it: each grid slot gives
/// up one item and takes its remainder (`defaultCraftingReminder`). The
/// result itself stays as the click left it until the server sends the next.
// TODO: a remainder whose slot still holds another item goes to
// `Inventory.add`, else is dropped; neither is predicted.
fn take_crafted_result(menu: &mut Menu, grid: std::ops::Range<usize>) {
    for s in grid {
        let Some(input) = menu.get(s).and_then(ItemStack::as_present) else {
            continue;
        };
        let remainder = crafting_remainder(input.kind).map(|kind| ItemStack::new(kind, 1));
        shrink_slot(menu, s, 1);
        let (Some(mut remainder), Some(slot)) = (remainder, menu.get_mut(s)) else {
            continue;
        };
        if slot.is_empty() {
            *slot = remainder;
        } else if same_item(slot, &remainder) {
            merge_into(slot, &mut remainder);
        }
    }
}

/// Move up to `amount` of `carried` into `slot` (empty or same item), capped to
/// the item's max stack and the slot's own limit, like vanilla
/// `Slot::safeInsert`.
fn safe_insert(
    kind: ContainerKind,
    s: usize,
    slot: &mut ItemStack,
    carried: &mut ItemStack,
    amount: i32,
) {
    let ItemStack::Present(c) = carried.clone() else {
        return;
    };
    let max = kind.max_stack_size(s, &c);
    let take = match slot {
        ItemStack::Empty => amount.min(c.count).min(max),
        ItemStack::Present(d) => amount.min(c.count).min((max - d.count).max(0)),
    };
    if take <= 0 {
        return;
    }
    match slot {
        ItemStack::Present(d) => d.count += take,
        ItemStack::Empty => {
            let mut d = c;
            d.count = take;
            *slot = ItemStack::Present(d);
        }
    }
    shrink(carried, take);
}

/// Vanilla `Player.getEquipmentSlotForItem`: the slot the player wears
/// `item` in, if it is something they can wear.
fn worn_slot(item: &ItemStackData) -> Option<EquipmentSlot> {
    item.component::<Equippable>()
        .filter(crate::player::interaction::player_can_equip)
        .map(|equippable| equippable.slot)
}

/// Vanilla `InventoryMenu.quickMoveStack`: the craft result goes to the
/// inventory from its end, the craft grid and armor to its start, and an
/// inventory slot to the item's free armor slot or the free offhand, else
/// across between the main rows and the hotbar.
fn player_quick_move(kind: ContainerKind, menu: &mut Menu, s: usize) {
    const INVENTORY: std::ops::Range<usize> = MAIN_START..OFFHAND;
    const HOTBAR_START: usize = 36;
    let free = |menu: &Menu, slot: usize| menu.get(slot).is_some_and(ItemStack::is_empty);
    let worn_in = menu
        .get(s)
        .and_then(ItemStack::as_present)
        .and_then(worn_slot);
    let armor = worn_in.and_then(|slot| {
        let at = ARMOR_START + ARMOR_EQUIPMENT.iter().position(|e| *e == slot)?;
        free(menu, at).then_some(at)
    });
    let range = match (s, armor) {
        (CRAFT_OUTPUT, _) => {
            move_item_stack_to(kind, menu, s, INVENTORY, true);
            return;
        }
        (CRAFT_INPUT_START..ARMOR_END, _) => INVENTORY,
        (_, Some(armor)) => armor..armor + 1,
        _ if worn_in == Some(EquipmentSlot::Offhand) && free(menu, OFFHAND) => OFFHAND..OFFHAND + 1,
        (MAIN_START..HOTBAR_START, _) => HOTBAR_START..OFFHAND,
        (HOTBAR_START..OFFHAND, _) => MAIN_START..HOTBAR_START,
        _ => INVENTORY,
    };
    move_item_stack_to(kind, menu, s, range, false);
}

/// Vanilla `CraftingMenu.quickMoveStack`: the result goes to the inventory
/// from its end, the grid to its start, and an inventory slot to the grid,
/// else across between the main rows and the hotbar.
fn crafting_quick_move(kind: ContainerKind, menu: &mut Menu, s: usize) {
    const INVENTORY: std::ops::Range<usize> = 10..46;
    const HOTBAR_START: usize = 37;
    match s {
        0 => move_item_stack_to(kind, menu, s, INVENTORY, true),
        _ if !INVENTORY.contains(&s) => move_item_stack_to(kind, menu, s, INVENTORY, false),
        _ if move_item_stack_to(kind, menu, s, TABLE_GRID, false) => true,
        _ if s < HOTBAR_START => move_item_stack_to(kind, menu, s, HOTBAR_START..46, false),
        _ => move_item_stack_to(kind, menu, s, INVENTORY.start..HOTBAR_START, false),
    };
}

/// Shift-click, repeating until it stops making progress (vanilla loops too).
/// Chests move between the contents and player regions like `ChestMenu`
/// (player-bound reversed); the anvil, smithing table, stonecutter, loom and
/// merchant as [`input_quick_move`] does; the furnace moves its own slots to
/// the player region like `AbstractFurnaceMenu` (result reversed; player-slot
/// clicks never get predicted); the brewing stand does too, player-bound
/// reversed, and routes player slots by what each slot takes
/// (`BrewingStandMenu`). The crafter routes like a chest (`CrafterMenu`). The
/// player and crafting menus route as [`player_quick_move`] and
/// [`crafting_quick_move`] do.
fn quick_move(kind: ContainerKind, menu: &mut Menu, s: usize) {
    for _ in 0..menu.len() {
        let before = menu.get(s).map(ItemStack::count).unwrap_or(0);
        if before == 0 {
            break;
        }
        match kind {
            ContainerKind::Chest { .. }
            | ContainerKind::ShulkerBox
            | ContainerKind::Hopper
            | ContainerKind::Dispenser
            | ContainerKind::Crafter { .. } => {
                let split = kind.inv_start();
                if s < split {
                    move_item_stack_to(kind, menu, s, split..menu.len(), true);
                } else {
                    move_item_stack_to(kind, menu, s, 0..split, false);
                }
            }
            ContainerKind::Anvil => input_quick_move(kind, menu, s, Some(0..kind.inv_start() - 1)),
            ContainerKind::Smithing(recipes) => {
                let inputs = smithing_can_move_into_inputs(recipes, menu, s)
                    .then_some(0..SMITHING_RESULT_SLOT);
                input_quick_move(kind, menu, s, inputs);
            }
            ContainerKind::Stonecutter(recipes) => {
                let accepted = recipes
                    .zip(menu[s].as_present())
                    .is_some_and(|(recipes, item)| {
                        crate::ui::recipe_book::stonecutter_accepts(recipes, item)
                    });
                let input = accepted.then_some(0..STONECUTTER_RESULT_SLOT);
                input_quick_move(kind, menu, s, input);
            }
            ContainerKind::Loom => {
                let input = menu[s].as_present().and_then(loom_input);
                input_quick_move(kind, menu, s, input.map(|input| input..input + 1));
            }
            ContainerKind::Merchant => input_quick_move(kind, menu, s, None),
            ContainerKind::CartographyTable => {
                let input = menu[s].as_present().and_then(cartography_input);
                input_quick_move(kind, menu, s, input.map(|input| input..input + 1));
            }
            ContainerKind::Beacon(recipes) => {
                let pays = menu[BEACON_PAYMENT_SLOT].is_empty()
                    && menu[s]
                        .as_present()
                        .is_some_and(|item| item.count == 1 && beacon_accepts(recipes, item));
                let payment = pays.then_some(BEACON_PAYMENT_SLOT..kind.inv_start());
                input_quick_move(kind, menu, s, payment);
            }
            ContainerKind::Furnace => {
                move_item_stack_to(kind, menu, s, 3..menu.len(), s == 2);
            }
            ContainerKind::BrewingStand(_) => {
                let inv_start = kind.inv_start();
                if s < inv_start {
                    move_item_stack_to(kind, menu, s, inv_start..menu.len(), true);
                } else if !brewing_quick_move_from_player(kind, menu, s) {
                    break;
                }
            }
            ContainerKind::Enchantment => {
                // Vanilla `EnchantmentMenu.quickMoveStack`: menu slots go to
                // the player region; lapis fills its slot; anything else moves
                // a single item into the empty item slot.
                if s < 2 {
                    move_item_stack_to(kind, menu, s, 2..menu.len(), true);
                } else if menu
                    .get(s)
                    .and_then(ItemStack::as_present)
                    .is_some_and(|d| d.kind == ItemKind::LapisLazuli)
                {
                    move_item_stack_to(kind, menu, s, 1..2, true);
                } else if menu.first().is_some_and(ItemStack::is_empty)
                    && let ItemStack::Present(d) = take_slot(menu, s)
                {
                    put_slot(menu, s, with_count(d.clone(), d.count - 1));
                    put_slot(menu, 0, with_count(d, 1));
                }
            }
            ContainerKind::Player => player_quick_move(kind, menu, s),
            ContainerKind::CraftingTable => crafting_quick_move(kind, menu, s),
        }
        if menu.get(s).map(ItemStack::count).unwrap_or(0) == before {
            break;
        }
    }
}

/// Vanilla `AbstractContainerMenu.moveItemStackTo`: first merge into matching
/// stacks across `range` (back to front when `reverse`), then place what's
/// left into the first empty slot that accepts it, each up to the slot's
/// limit. Returns whether anything moved.
/// The `quickMoveStack` of a menu with a few inputs then a result: the result
/// goes to the player region from its end, the inputs to it from its start,
/// and a player stack to the `inputs` that take it, else between the main
/// inventory and the hotbar.
fn input_quick_move(
    kind: ContainerKind,
    menu: &mut Menu,
    s: usize,
    inputs: Option<std::ops::Range<usize>>,
) {
    let player = kind.inv_start()..kind.inv_end();
    if s < player.start {
        let from_end = s + 1 == player.start;
        move_item_stack_to(kind, menu, s, player, from_end);
    } else if let Some(inputs) = inputs {
        move_item_stack_to(kind, menu, s, inputs, false);
    } else {
        move_within_player(kind, menu, s);
    }
}

fn beacon_accepts(recipes: Option<&RecipeBookState>, item: &ItemStackData) -> bool {
    recipes.is_none_or(|recipes| {
        recipes
            .item_tags()
            .is_tagged("beacon_payment_items", item.kind)
    })
}

/// A player-region stack to the hotbar from the main inventory, or back:
/// the last branch of most `quickMoveStack`s.
fn move_within_player(kind: ContainerKind, menu: &mut Menu, s: usize) {
    let hotbar = usize::from(kind.hotbar_menu_slot(0));
    if s < hotbar {
        move_item_stack_to(kind, menu, s, hotbar..kind.inv_end(), false);
    } else {
        move_item_stack_to(kind, menu, s, kind.inv_start()..hotbar, false);
    }
}

/// A result slot its menu fills from the inputs.
trait ComputedResult {
    const SLOT: usize;

    fn may_pickup(&self, _menu: &[ItemStack]) -> bool {
        true
    }

    /// `Slot.onTake`, once `taken` has left the result slot.
    fn on_take(&mut self, menu: &mut Menu, taken: &ItemStack);

    /// `Item.onCraftedBy`, on a stack leaving the slot.
    fn on_crafted(_stack: &mut ItemStack) {}

    /// `Slot.setChanged`.
    fn set_changed(&mut self, _menu: &mut Menu) {}
}

/// `MerchantResultSlot`: `mayPickup` wants the active offer paid for, and a
/// take pays and re-fills the result.
impl ComputedResult for MerchantState {
    const SLOT: usize = MERCHANT_RESULT_SLOT;

    fn may_pickup(&self, menu: &[ItemStack]) -> bool {
        Self::may_pickup(self, menu)
    }

    fn on_take(&mut self, menu: &mut Menu, _taken: &ItemStack) {
        // The result slot's `setChanged` re-fills it, then `onTake`.
        self.update_sell_item(menu);
        Self::on_take(self, menu);
    }

    fn set_changed(&mut self, menu: &mut Menu) {
        self.update_sell_item(menu);
    }
}

/// `LoomMenu`'s result slot: a take uses a banner and a dye, and
/// `slotsChanged` then makes the same result again while both remain.
struct LoomResult;

impl ComputedResult for LoomResult {
    const SLOT: usize = LOOM_RESULT_SLOT;

    fn on_take(&mut self, menu: &mut Menu, taken: &ItemStack) {
        shrink_slot(menu, LOOM_BANNER_SLOT, 1);
        shrink_slot(menu, LOOM_DYE_SLOT, 1);
        let refills = menu[LOOM_BANNER_SLOT].is_present() && menu[LOOM_DYE_SLOT].is_present();
        let result = if refills {
            taken.clone()
        } else {
            ItemStack::Empty
        };
        put_slot(menu, LOOM_RESULT_SLOT, result);
    }
}

// TODO: a filled map's id from before 1.20.5, whose NBT the translation drops,
// so the screen shows such a map blank.
fn cartography_map(item: &ItemStackData) -> bool {
    item.has_component(DataComponentKind::MapId)
        // Through 1.21.1 the slot takes any filled map.
        || item.kind == ItemKind::FilledMap && crate::version::session_protocol() < 768
}

fn cartography_additional(kind: ItemKind) -> bool {
    matches!(kind, ItemKind::Paper | ItemKind::Map | ItemKind::GlassPane)
}

/// The input slot `CartographyTableMenu.quickMoveStack` moves `item` to.
fn cartography_input(item: &ItemStackData) -> Option<usize> {
    if cartography_map(item) {
        Some(CARTOGRAPHY_MAP_SLOT)
    } else if cartography_additional(item.kind) {
        Some(CARTOGRAPHY_ADDITIONAL_SLOT)
    } else {
        None
    }
}

/// `CartographyTableMenu`'s result slot: `onCraftedBy` drops
/// `MAP_POST_PROCESSING`, which the server applies, and a take uses one of
/// each input.
struct CartographyResult;

impl ComputedResult for CartographyResult {
    const SLOT: usize = CARTOGRAPHY_RESULT_SLOT;

    fn on_take(&mut self, menu: &mut Menu, _taken: &ItemStack) {
        shrink_slot(menu, CARTOGRAPHY_MAP_SLOT, 1);
        shrink_slot(menu, CARTOGRAPHY_ADDITIONAL_SLOT, 1);
        crate::ui::cartography_table::slots_changed(menu);
    }

    fn on_crafted(stack: &mut ItemStack) {
        if let ItemStack::Present(stack) = stack {
            stack
                .component_patch
                .forget(DataComponentKind::MapPostProcessing);
        }
    }
}

pub fn merchant_result_click(
    trade: &mut MerchantState,
    slots: &[ItemStack],
    cursor: &mut ItemStack,
    op: &ClickOperation,
) -> Option<Vec<(u16, ItemStack)>> {
    computed_result_click(ContainerKind::Merchant, trade, slots, cursor, op)
}

pub fn loom_result_click(
    slots: &[ItemStack],
    cursor: &mut ItemStack,
    op: &ClickOperation,
) -> Option<Vec<(u16, ItemStack)>> {
    computed_result_click(ContainerKind::Loom, &mut LoomResult, slots, cursor, op)
}

/// A computed result slot under a click, which the generic paths don't
/// cover: the container hands over the whole result whatever the amount
/// (`ResultContainer.removeItem`), and every take ends in `onTake`. `None`
/// for a click elsewhere or one the generic paths predict (a creative clone).
// TODO: a pickup with a bundle on the cursor or as the result is predicted
// as changing nothing; vanilla still takes a bundle result with an empty
// cursor.
fn computed_result_click<R: ComputedResult>(
    kind: ContainerKind,
    result: &mut R,
    slots: &[ItemStack],
    cursor: &mut ItemStack,
    op: &ClickOperation,
) -> Option<Vec<(u16, ItemStack)>> {
    let s = R::SLOT;
    if op.slot_num().map(usize::from) != Some(s) {
        return None;
    }
    let mut menu = kind.build_menu(slots);
    // `Slot.tryRemove`: the whole result.
    let take = |result: &mut R, menu: &mut Menu| {
        let mut stack = take_slot(menu, s);
        R::on_crafted(&mut stack);
        result.on_take(menu, &stack);
        stack
    };
    match op {
        ClickOperation::Pickup(_) => {
            if bundle_contents(cursor).is_some() || bundle_contents(&menu[s]).is_some() {
                return Some(Vec::new());
            }
            if menu[s].is_present() && result.may_pickup(&menu) {
                if cursor.is_empty() {
                    *cursor = take(result, &mut menu);
                } else if same_item(cursor, &menu[s])
                    && cursor.count() + menu[s].count() <= cursor.kind().max_stack_size()
                {
                    let mut taken = take(result, &mut menu);
                    merge_into(cursor, &mut taken);
                }
            }
            // `slot.setChanged`.
            result.set_changed(&mut menu);
        }
        // `doClick` QUICK_MOVE: `quickMoveStack` again while the result is
        // the same item.
        ClickOperation::QuickMove(_) if result.may_pickup(&menu) => {
            let player = kind.inv_start()..kind.inv_end();
            // Before the move, so a full inventory still changes the result.
            R::on_crafted(&mut menu[s]);
            while let taken @ ItemStack::Present(_) = menu[s].clone()
                && move_item_stack_to(kind, &mut menu, s, player.clone(), true)
            {
                result.on_take(&mut menu, &taken);
                if menu[s].kind() != taken.kind() {
                    break;
                }
            }
        }
        ClickOperation::QuickMove(_) => {}
        // `doClick` THROW: one take, or for a stack throw again while the
        // result is the same item.
        ClickOperation::Throw(throw) if cursor.is_empty() => {
            while menu[s].is_present() && result.may_pickup(&menu) {
                let thrown = take(result, &mut menu);
                if matches!(throw, ThrowClick::Single { .. }) || menu[s].kind() != thrown.kind() {
                    break;
                }
            }
        }
        ClickOperation::Throw(_) => {}
        // `doClick` SWAP: only into an empty slot.
        // TODO: the offhand (button 40), which isn't one of this menu's
        // slots.
        ClickOperation::Swap(swap) => {
            let target = usize::from(kind.swap_target_slot(swap.target_slot)?);
            if menu[target].is_empty() && menu[s].is_present() && result.may_pickup(&menu) {
                let taken = take(result, &mut menu);
                put_slot(&mut menu, target, taken);
            }
        }
        _ => return None,
    }
    Some(changed_slots(slots, &menu))
}

/// The `LoomMenu` input slot `item` goes in, if any.
fn loom_input(item: &ItemStackData) -> Option<usize> {
    if BANNERS.contains(&item.kind) {
        Some(LOOM_BANNER_SLOT)
    } else if LOOM_DYES.contains(&item.kind) && item.component::<Dye>().is_some() {
        Some(LOOM_DYE_SLOT)
    } else if LOOM_PATTERNS.contains(&item.kind)
        && item.component::<ProvidesBannerPatterns>().is_some()
    {
        Some(LOOM_PATTERN_SLOT)
    } else {
        None
    }
}

/// Vanilla `MerchantMenu.tryMoveItems`, run when a trade is picked: the
/// payments go back to the inventory, and if both slots are then empty the
/// picked offer's costs are moved in from it.
pub fn merchant_try_move_items(menu: &mut Menu, offers: &[crate::trade::Offer], selected: i32) {
    let kind = ContainerKind::Merchant;
    let Some(offer) = usize::try_from(selected).ok().and_then(|i| offers.get(i)) else {
        return;
    };
    for payment in 0..MERCHANT_RESULT_SLOT {
        if menu[payment].is_present()
            && !move_item_stack_to(kind, menu, payment, kind.inv_start()..kind.inv_end(), true)
        {
            return;
        }
    }
    if menu[0].is_empty() && menu[1].is_empty() {
        merchant_fill_payment(menu, 0, &offer.cost_a);
        if let Some(cost) = &offer.cost_b {
            merchant_fill_payment(menu, 1, cost);
        }
    }
}

/// `MerchantMenu.moveFromInventoryToPaymentSlot`: stacks that pay `cost`,
/// taken from the inventory in order until the payment slot is full.
fn merchant_fill_payment(menu: &mut Menu, slot: usize, cost: &crate::trade::ItemCost) {
    let kind = ContainerKind::Merchant;
    for from in kind.inv_start()..kind.inv_end() {
        let ItemStack::Present(held) = &menu[from] else {
            continue;
        };
        if !cost.test(&menu[from]) {
            continue;
        }
        let payment = menu[slot].clone();
        if payment.is_present() && !same_item(&menu[from], &payment) {
            continue;
        }
        let max = held.kind.max_stack_size();
        let moved = (max - payment.count()).min(held.count);
        let filled = with_count(held.clone(), payment.count() + moved);
        shrink_slot(menu, from, moved);
        put_slot(menu, slot, filled);
        if menu[slot].count() >= max {
            break;
        }
    }
}

/// Whether a smithing input slot takes `item`: its property set has it, or
/// there's none to test with.
fn smithing_accepts(recipes: Option<&RecipeBookState>, s: usize, item: &ItemStackData) -> bool {
    recipes
        .and_then(|recipes| recipes.data.item_sets.get(SMITHING_INPUTS[s]))
        .is_none_or(|set| set.contains(&(item.kind as u32)))
}

/// `SmithingMenu.canMoveIntoInputSlots`: some empty input slot takes the
/// stack in slot `s`.
fn smithing_can_move_into_inputs(recipes: Option<&RecipeBookState>, menu: &Menu, s: usize) -> bool {
    let Some(ItemStack::Present(item)) = menu.get(s) else {
        return false;
    };
    (0..SMITHING_RESULT_SLOT).any(|slot| {
        menu.get(slot).is_some_and(ItemStack::is_empty) && smithing_accepts(recipes, slot, item)
    })
}

fn move_item_stack_to(
    kind: ContainerKind,
    menu: &mut Menu,
    src: usize,
    range: std::ops::Range<usize>,
    reverse: bool,
) -> bool {
    let mut moving = take_slot(menu, src);
    let before = moving.count();
    let indices: Vec<usize> = if reverse {
        range.rev().collect()
    } else {
        range.collect()
    };

    if moving
        .as_present()
        .is_some_and(|d| d.kind.max_stack_size() > 1)
    {
        for &i in &indices {
            if moving.is_empty() {
                break;
            }
            if let Some(slot) = menu.get_mut(i)
                && same_item(slot, &moving)
                && let ItemStack::Present(d) = slot
            {
                let room = (kind.max_stack_size(i, d) - d.count)
                    .max(0)
                    .min(moving.count());
                d.count += room;
                shrink(&mut moving, room);
            }
        }
    }

    if let ItemStack::Present(data) = moving.clone() {
        for &i in &indices {
            if !kind.may_place(i, &data) {
                continue;
            }
            if let Some(slot) = menu.get_mut(i)
                && slot.is_empty()
            {
                let placed = data.count.min(kind.max_stack_size(i, &data));
                *slot = with_count(data.clone(), placed);
                shrink(&mut moving, placed);
                break;
            }
        }
    }

    let moved = moving.count() != before;
    put_slot(menu, src, moving);
    moved
}

/// Double-click on `slot`: gather matching items from every slot but the
/// crafting-result slot onto the cursor up to a full stack, partial stacks
/// first (vanilla `PICKUP_ALL` + `canTakeItemForPickAll`), unless `slot`
/// holds an item: the first click swapped it with the one carried.
// TODO: vanilla still gathers over an item that `mayPickup` refuses
// (binding-cursed armor outside creative), which isn't modelled.
fn pickup_all(kind: ContainerKind, menu: &mut Menu, cursor: &mut ItemStack, slot: usize) {
    let ItemStack::Present(carried) = cursor else {
        return;
    };
    let Some(ItemStack::Empty) = menu.get(slot) else {
        return;
    };
    let max = carried.kind.max_stack_size();
    for pass in 0..2 {
        for s in 0..menu.len() {
            if Some(s) == kind.crafting_result_slot() {
                continue;
            }
            if cursor.count() >= max {
                break;
            }
            let slot_count = menu.get(s).map(ItemStack::count).unwrap_or(0);
            if slot_count == 0 || !same_item(cursor, menu.get(s).unwrap()) {
                continue;
            }
            if pass == 0 && slot_count >= max {
                continue; // leave full stacks for the second pass
            }
            let take = (max - cursor.count()).min(slot_count);
            let taken = menu[s].clone();
            shrink_slot(menu, s, take);
            if let ItemStack::Present(c) = cursor {
                c.count += take;
            }
            // The loom's result is gathered too (`canTakeItemForPickAll`), and
            // its `onTake` may refill it for the second pass.
            if matches!(kind, ContainerKind::Loom) && s == LOOM_RESULT_SLOT {
                LoomResult.on_take(menu, &taken);
            }
        }
    }
}

fn merge_into(dst: &mut ItemStack, src: &mut ItemStack) {
    if let (ItemStack::Present(d), ItemStack::Present(s)) = (&mut *dst, &mut *src) {
        let moved = (d.kind.max_stack_size() - d.count).max(0).min(s.count);
        d.count += moved;
        s.count -= moved;
    }
    src.update_empty();
}

fn take_slot(menu: &mut Menu, s: usize) -> ItemStack {
    menu.get_mut(s)
        .map(std::mem::take)
        .unwrap_or(ItemStack::Empty)
}

fn put_slot(menu: &mut Menu, s: usize, item: ItemStack) {
    if let Some(sl) = menu.get_mut(s) {
        *sl = item;
    }
}

fn shrink(item: &mut ItemStack, n: i32) {
    if let ItemStack::Present(d) = item {
        d.count -= n;
    }
    item.update_empty();
}

fn shrink_slot(menu: &mut Menu, s: usize, n: i32) {
    if let Some(sl) = menu.get_mut(s) {
        shrink(sl, n);
    }
}

fn same_item(a: &ItemStack, b: &ItemStack) -> bool {
    match (a, b) {
        (ItemStack::Present(x), ItemStack::Present(y)) => x.is_same_item_and_components(y),
        _ => false,
    }
}

fn with_count(mut data: ItemStackData, count: i32) -> ItemStack {
    if count > 0 {
        data.count = count;
        ItemStack::Present(data)
    } else {
        ItemStack::Empty
    }
}

#[cfg(test)]
mod bundle_tests {
    use super::*;
    use crate::ui::bundle::Sound;

    fn bundle(items: Vec<ItemStack>) -> ItemStack {
        ItemStack::new(ItemKind::Bundle, 1).with(&BundleContents { items })
    }

    /// A right-click on a player-inventory bundle, with the hovered selection.
    fn right_click(
        slot_bundle: ItemStack,
        selection: Option<(u16, i32)>,
    ) -> (ItemStack, BundleClick) {
        let mut slots = vec![ItemStack::Empty; crate::player::inventory::PLAYER_SLOTS];
        slots[9] = slot_bundle;
        let mut cursor = ItemStack::Empty;
        let mut click = BundleClick {
            selection,
            ..Default::default()
        };
        apply_click(
            ContainerKind::Player,
            &slots,
            &mut cursor,
            &ClickOperation::Pickup(PickupClick::Right { slot: Some(9) }),
            false,
            &mut click,
        );
        (cursor, click)
    }

    #[test]
    fn removing_the_selected_entry_clears_the_selection() {
        let stacks = bundle(vec![
            ItemStack::new(ItemKind::Stone, 3),
            ItemStack::new(ItemKind::Dirt, 2),
        ]);
        let (cursor, click) = right_click(stacks, Some((9, 1)));
        assert_eq!(cursor.as_present().map(|d| d.kind), Some(ItemKind::Dirt));
        assert_eq!(click.selection, None);
        assert_eq!(click.sound, Some(Sound::RemoveOne));
    }

    #[test]
    fn a_selection_on_another_slot_survives() {
        let (cursor, click) = right_click(
            bundle(vec![ItemStack::new(ItemKind::Stone, 3)]),
            Some((10, 0)),
        );
        assert_eq!(cursor.as_present().map(|d| d.kind), Some(ItemKind::Stone));
        assert_eq!(click.selection, Some((10, 0)));
    }
}

#[cfg(test)]
mod drop_tests {
    use super::*;

    #[test]
    fn only_a_click_that_drops_an_item_swings() {
        let stone = ItemStack::new(ItemKind::Stone, 5);
        let slots = [stone.clone(), ItemStack::Empty];
        let throw = |slot| ClickOperation::Throw(ThrowClick::Single { slot });
        let outside = ClickOperation::Pickup(PickupClick::Left { slot: None });

        assert!(drops_item(&slots, &ItemStack::Empty, &throw(0)));
        assert!(drops_item(
            &slots,
            &ItemStack::Empty,
            &ClickOperation::Throw(ThrowClick::All { slot: 0 })
        ));
        assert!(!drops_item(&slots, &ItemStack::Empty, &throw(1)));
        // A throw does nothing with a stack carried.
        assert!(!drops_item(&slots, &stone, &throw(0)));

        assert!(drops_item(&slots, &stone, &outside));
        assert!(drops_item(
            &slots,
            &stone,
            &ClickOperation::Pickup(PickupClick::Right { slot: None })
        ));
        assert!(!drops_item(&slots, &ItemStack::Empty, &outside));

        let pickup = ClickOperation::Pickup(PickupClick::Left { slot: Some(0) });
        assert!(!drops_item(&slots, &ItemStack::Empty, &pickup));
    }
}

#[cfg(test)]
mod quick_move_tests {
    use super::*;
    use crate::player::click::CloneClick;

    #[test]
    fn hopper_and_dispenser_shift_clicks_cross_at_the_player_inventory() {
        for kind in [ContainerKind::Hopper, ContainerKind::Dispenser] {
            let last = kind.slot_count() - 1;
            let mut slots = vec![ItemStack::Empty; kind.slot_count()];
            slots[0] = ItemStack::new(ItemKind::Stone, 5);
            let mut menu = kind.build_menu(&slots);

            // Contents fill the player inventory from the end of the hotbar.
            quick_move(kind, &mut menu, 0);
            assert!(menu.first().is_some_and(ItemStack::is_empty));
            assert_eq!(menu.get(last).map(ItemStack::count), Some(5));

            // The player inventory fills the contents from the first slot.
            quick_move(kind, &mut menu, last);
            assert_eq!(menu.first().map(ItemStack::count), Some(5));
        }
    }

    /// A `kind` menu holding `slots`.
    fn menu_with(kind: ContainerKind, slots: &[(usize, ItemStack)]) -> Menu {
        let mut menu = vec![ItemStack::Empty; kind.slot_count()];
        for (slot, stack) in slots {
            menu[*slot] = stack.clone();
        }
        menu
    }

    /// The menu after shift-clicking slot `s` of `kind` holding `slots`.
    fn shift_clicked(kind: ContainerKind, slots: &[(usize, ItemStack)], s: usize) -> Menu {
        let mut menu = menu_with(kind, slots);
        quick_move(kind, &mut menu, s);
        menu
    }

    /// The menu and cursor after double-clicking slot `s` of the player
    /// menu holding `slots`, with `cursor` carried.
    fn double_clicked(
        slots: &[(usize, ItemStack)],
        mut cursor: ItemStack,
        s: usize,
    ) -> (Menu, ItemStack) {
        let kind = ContainerKind::Player;
        let mut menu = menu_with(kind, slots);
        pickup_all(kind, &mut menu, &mut cursor, s);
        (menu, cursor)
    }

    #[test]
    fn a_double_click_takes_the_refilled_loom_result_again() {
        let kind = ContainerKind::Loom;
        let banners = |count| ItemStack::new(ItemKind::WhiteBanner, count);
        // An input the gather skips, as one short of the result's layer is.
        let input = |count| ItemStack::new(ItemKind::BlueBanner, count);
        let dyes = ItemStack::new(ItemKind::RedDye, 3);
        let mut menu = menu_with(
            kind,
            &[
                (LOOM_BANNER_SLOT, input(3)),
                (LOOM_DYE_SLOT, dyes),
                (LOOM_RESULT_SLOT, banners(1)),
            ],
        );
        let mut cursor = banners(1);
        pickup_all(kind, &mut menu, &mut cursor, 5);

        assert_eq!(cursor.count(), 3);
        assert_eq!(menu[LOOM_BANNER_SLOT].count(), 1);
    }

    #[test]
    fn a_double_click_gathers_only_over_an_empty_slot() {
        let sticks = |count| ItemStack::new(ItemKind::Stick, count);
        let rows = [(10, sticks(3)), (11, sticks(4))];

        // Over an empty slot, even one the carried item can't go in.
        for clicked in [9, 5] {
            let (menu, cursor) = double_clicked(&rows, sticks(1), clicked);
            assert_eq!(cursor.count(), 8);
            assert!(filled(&menu).is_empty());
        }

        // The first click swapped the sticks with the cobblestone carried.
        let mut swapped = rows.to_vec();
        swapped.push((9, ItemStack::new(ItemKind::Cobblestone, 1)));
        let (menu, cursor) = double_clicked(&swapped, sticks(1), 9);
        assert_eq!(cursor.count(), 1);
        assert_eq!(filled(&menu).len(), 3);

        // A click outside the menu.
        let (_, cursor) = double_clicked(&rows, sticks(1), -999i16 as usize);
        assert_eq!(cursor.count(), 1);
    }

    /// The slots of `menu` that hold something.
    fn filled(menu: &Menu) -> Vec<(usize, ItemKind, i32)> {
        let held = menu
            .iter()
            .enumerate()
            .filter(|(_, stack)| stack.is_present());
        held.map(|(slot, stack)| (slot, stack.kind(), stack.count()))
            .collect()
    }

    #[test]
    fn player_shift_clicks_equip_armor_and_cross_between_rows_and_hotbar() {
        let kind = ContainerKind::Player;
        let helmet = ItemStack::new(ItemKind::IronHelmet, 1);
        let stone = ItemStack::new(ItemKind::Stone, 5);

        // An armor piece goes to its own free slot, from the rows or the
        // hotbar.
        for from in [9, 36] {
            let menu = shift_clicked(kind, &[(from, helmet.clone())], from);
            assert_eq!(filled(&menu), [(5, ItemKind::IronHelmet, 1)]);
        }
        // With that slot taken it crosses like anything else.
        let worn = (5, ItemStack::new(ItemKind::GoldenHelmet, 1));
        let menu = shift_clicked(kind, &[worn, (9, helmet.clone())], 9);
        assert_eq!(filled(&menu)[1], (36, ItemKind::IronHelmet, 1));
        // A shield goes to the free offhand.
        let shield = ItemStack::new(ItemKind::Shield, 1);
        let menu = shift_clicked(kind, &[(9, shield)], 9);
        assert_eq!(filled(&menu), [(45, ItemKind::Shield, 1)]);

        let menu = shift_clicked(kind, &[(9, stone.clone())], 9);
        assert_eq!(filled(&menu), [(36, ItemKind::Stone, 5)]);
        let menu = shift_clicked(kind, &[(36, stone.clone())], 36);
        assert_eq!(filled(&menu), [(9, ItemKind::Stone, 5)]);
        // Worn armor and the craft grid go to the first free inventory slot.
        for from in [1, 5] {
            let menu = shift_clicked(kind, &[(from, helmet.clone())], from);
            assert_eq!(filled(&menu), [(9, ItemKind::IronHelmet, 1)]);
        }
        let menu = shift_clicked(kind, &[(45, stone)], 45);
        assert_eq!(filled(&menu), [(9, ItemKind::Stone, 5)]);
    }

    #[test]
    fn crafting_table_shift_clicks_fill_the_grid_then_cross() {
        let kind = ContainerKind::CraftingTable;
        let stone = ItemStack::new(ItemKind::Stone, 5);

        let menu = shift_clicked(kind, &[(10, stone.clone())], 10);
        assert_eq!(filled(&menu), [(1, ItemKind::Stone, 5)]);
        let menu = shift_clicked(kind, &[(1, stone.clone())], 1);
        assert_eq!(filled(&menu), [(10, ItemKind::Stone, 5)]);

        // With the grid full, the rows and the hotbar swap.
        let wood = ItemStack::new(ItemKind::OakPlanks, 64);
        let grid = (1..10).map(|slot| (slot, wood.clone()));
        let from_rows: Vec<_> = grid.clone().chain([(10, stone.clone())]).collect();
        assert_eq!(
            filled(&shift_clicked(kind, &from_rows, 10))[9],
            (37, ItemKind::Stone, 5)
        );
        let from_hotbar: Vec<_> = grid.chain([(37, stone)]).collect();
        assert_eq!(
            filled(&shift_clicked(kind, &from_hotbar, 37))[9],
            (10, ItemKind::Stone, 5)
        );
    }

    /// A predicted left click on `slot`.
    fn left_click(
        kind: ContainerKind,
        slots: &[ItemStack],
        cursor: &mut ItemStack,
        slot: u16,
    ) -> Vec<(u16, ItemStack)> {
        let op = ClickOperation::Pickup(PickupClick::Left { slot: Some(slot) });
        click(kind, slots, cursor, op)
    }

    fn click(
        kind: ContainerKind,
        slots: &[ItemStack],
        cursor: &mut ItemStack,
        op: ClickOperation,
    ) -> Vec<(u16, ItemStack)> {
        apply_click(kind, slots, cursor, &op, false, &mut BundleClick::default())
    }

    /// Planks crafted from the logs in the player's own grid.
    fn crafted(logs: i32) -> Vec<ItemStack> {
        let mut slots = vec![ItemStack::Empty; ContainerKind::Player.slot_count()];
        slots[0] = ItemStack::new(ItemKind::OakPlanks, 4);
        slots[1] = ItemStack::new(ItemKind::OakLog, logs);
        slots
    }

    #[test]
    fn taking_a_crafted_result_uses_up_the_grid() {
        let kind = ContainerKind::Player;
        let logs = |count| ItemStack::new(ItemKind::OakLog, count);
        let planks = |count| ItemStack::new(ItemKind::OakPlanks, count);

        let mut cursor = ItemStack::Empty;
        let changed = left_click(kind, &crafted(3), &mut cursor, 0);
        assert_eq!(changed, vec![(0, ItemStack::Empty), (1, logs(2))]);
        assert_eq!(cursor, planks(4));

        // The next result stacks onto the carried one, and the last log goes.
        let changed = left_click(kind, &crafted(1), &mut cursor, 0);
        assert_eq!(changed, vec![(0, ItemStack::Empty), (1, ItemStack::Empty)]);
        assert_eq!(cursor, planks(8));

        // One that would not all fit is not taken.
        let mut cursor = planks(61);
        assert!(left_click(kind, &crafted(3), &mut cursor, 0).is_empty());
        assert_eq!(cursor, planks(61));

        // A right click and a single throw take the whole result too.
        let mut cursor = ItemStack::Empty;
        let right = ClickOperation::Pickup(PickupClick::Right { slot: Some(0) });
        let changed = click(kind, &crafted(3), &mut cursor, right);
        assert_eq!(changed, vec![(0, ItemStack::Empty), (1, logs(2))]);
        assert_eq!(cursor, planks(4));
        let mut cursor = ItemStack::Empty;
        let throw = ClickOperation::Throw(ThrowClick::Single { slot: 0 });
        let changed = click(kind, &crafted(3), &mut cursor, throw);
        assert_eq!(changed, vec![(0, ItemStack::Empty), (1, logs(2))]);

        // A shift-click sends it to the end of the inventory.
        let mut cursor = ItemStack::Empty;
        let shift = ClickOperation::QuickMove(QuickMoveClick::Left { slot: 0 });
        let changed = click(kind, &crafted(3), &mut cursor, shift);
        assert_eq!(
            changed,
            vec![(0, ItemStack::Empty), (1, logs(2)), (44, planks(4))]
        );
    }

    /// Each case is what fastutil 8.5.18's map gives for the same slots.
    #[test]
    fn changed_slots_go_out_in_the_hash_maps_order() {
        let sent = |slots: &[u16]| -> Vec<u16> {
            let changed = slots.iter().map(|slot| (*slot, ItemStack::Empty)).collect();
            in_sent_order(changed)
                .into_iter()
                .map(|(slot, _)| slot)
                .collect()
        };
        assert_eq!(sent(&[6, 39]), [39, 6]);
        assert_eq!(sent(&[44, 1, 0]), [0, 1, 44]);
        assert_eq!(
            sent(&[1, 2, 3, 4, 9, 10, 36, 45]),
            [2, 4, 9, 10, 1, 3, 36, 45]
        );
        // Enough slots that the table grows.
        let all: Vec<u16> = (0..46).collect();
        assert_eq!(
            sent(&all),
            [
                0, 33, 29, 25, 37, 4, 12, 13, 8, 9, 30, 28, 24, 26, 18, 16, 17, 19, 23, 20, 22, 21,
                35, 39, 2, 27, 6, 15, 14, 31, 11, 10, 32, 1, 3, 34, 7, 38, 36, 5, 45, 44, 42, 41,
                40, 43
            ]
        );
    }

    #[test]
    fn a_crafted_result_leaves_its_inputs_remainders() {
        let kind = ContainerKind::CraftingTable;
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        slots[0] = ItemStack::new(ItemKind::Cake, 1);
        slots[1] = ItemStack::new(ItemKind::MilkBucket, 1);
        slots[5] = ItemStack::new(ItemKind::HoneyBottle, 2);
        slots[9] = ItemStack::new(ItemKind::Wheat, 1);
        let mut cursor = ItemStack::Empty;
        let changed = left_click(kind, &slots, &mut cursor, 0);
        assert_eq!(
            changed,
            vec![
                (0, ItemStack::Empty),
                (1, ItemStack::new(ItemKind::Bucket, 1)),
                (5, ItemStack::new(ItemKind::HoneyBottle, 1)),
                (9, ItemStack::Empty),
            ]
        );
    }

    #[test]
    fn crafter_result_sits_after_the_hotbar_and_ignores_clicks() {
        let kind = ContainerKind::Crafter { disabled: 0 };
        assert_eq!(kind.inv_end(), 45);
        assert_eq!(kind.hotbar_menu_slot(0), 36);
        assert_eq!(kind.hotbar_menu_slot(8), 44);

        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        slots[0] = ItemStack::new(ItemKind::Stone, 1);
        slots[45] = ItemStack::new(ItemKind::Stone, 1);
        let mut cursor = ItemStack::Empty;

        // The result is never predicted, and a grid click leaves it alone.
        let changed = left_click(kind, &slots, &mut cursor, 45);
        assert!(changed.is_empty());
        assert!(cursor.is_empty());
        let changed = left_click(kind, &slots, &mut cursor, 0);
        assert_eq!(changed, vec![(0, ItemStack::Empty)]);
        assert_eq!(cursor.count(), 1);
    }

    #[test]
    fn crafter_disabled_slots_refuse_items() {
        let kind = ContainerKind::Crafter { disabled: 0b1 };
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        slots[36] = ItemStack::new(ItemKind::Stone, 5);
        let mut menu = kind.build_menu(&slots);

        // A shift-click from the hotbar skips the disabled first slot.
        quick_move(kind, &mut menu, 36);
        assert!(menu.first().is_some_and(ItemStack::is_empty));
        assert_eq!(menu.get(1).map(ItemStack::count), Some(5));

        let mut cursor = ItemStack::new(ItemKind::Stone, 5);
        let empty = vec![ItemStack::Empty; kind.slot_count()];
        let changed = left_click(kind, &empty, &mut cursor, 0);
        assert!(changed.is_empty());
        assert_eq!(cursor.count(), 5);
    }

    /// 26.2's synced state: item tags, no brewing property sets.
    fn recipes_26_2() -> RecipeBookState {
        let mut recipes = RecipeBookState::default();
        recipes.set_item_tags(crate::recipe::ItemTags::from_entries([(
            BREWING_FUEL.to_owned(),
            vec![ItemKind::BlazePowder as u32],
        )]));
        recipes
    }

    /// 26.3's: the brewing property sets too, here with a datapack's stone as
    /// a potion input.
    fn recipes_26_3() -> RecipeBookState {
        let mut recipes = RecipeBookState::default();
        recipes.data.item_sets = [
            (
                BREWING_INPUT.to_owned(),
                vec![ItemKind::Potion as u32, ItemKind::Stone as u32],
            ),
            (
                BREWING_REAGENT.to_owned(),
                vec![ItemKind::NetherWart as u32],
            ),
        ]
        .into();
        recipes.set_item_tags(crate::recipe::ItemTags::from_entries([(
            BREWING_POTION_INPUTS.to_owned(),
            vec![ItemKind::GlassBottle as u32],
        )]));
        recipes
    }

    #[test]
    fn brewing_bottle_slots_take_one_potion_input() {
        let recipes = recipes_26_2();
        let kind = ContainerKind::BrewingStand(Some(&recipes));
        let slots = vec![ItemStack::Empty; kind.slot_count()];

        let mut cursor = ItemStack::new(ItemKind::GlassBottle, 3);
        let changed = left_click(kind, &slots, &mut cursor, 0);
        assert_eq!(changed, vec![(0, ItemStack::new(ItemKind::GlassBottle, 1))]);
        assert_eq!(cursor.count(), 2);

        let mut cursor = ItemStack::new(ItemKind::Stone, 3);
        let changed = left_click(kind, &slots, &mut cursor, 0);
        assert!(changed.is_empty());

        // The menu's own slots shift-click into the player inventory, hotbar
        // end first.
        let mut slots = slots;
        slots[3] = ItemStack::new(ItemKind::NetherWart, 4);
        let mut menu = kind.build_menu(&slots);
        quick_move(kind, &mut menu, 3);
        assert_eq!(menu.get(40).map(ItemStack::count), Some(4));
    }

    #[test]
    fn brewing_26_2_reads_the_fuel_tag_and_its_own_reagents() {
        let recipes = recipes_26_2();
        let kind = ContainerKind::BrewingStand(Some(&recipes));
        let slots = vec![ItemStack::Empty; kind.slot_count()];

        let mut cursor = ItemStack::new(ItemKind::BlazePowder, 2);
        let changed = left_click(kind, &slots, &mut cursor, 4);
        assert_eq!(changed, vec![(4, ItemStack::new(ItemKind::BlazePowder, 2))]);
        let mut cursor = ItemStack::new(ItemKind::Dirt, 2);
        assert!(left_click(kind, &slots, &mut cursor, 4).is_empty());

        // `PotionBrewing.addVanillaMixes`' ingredients.
        let mut cursor = ItemStack::new(ItemKind::NetherWart, 2);
        let changed = left_click(kind, &slots, &mut cursor, 3);
        assert_eq!(changed, vec![(3, ItemStack::new(ItemKind::NetherWart, 2))]);
        let mut cursor = ItemStack::new(ItemKind::Dirt, 2);
        assert!(left_click(kind, &slots, &mut cursor, 3).is_empty());
        assert!(!drag_slot_eligible(kind, &slots, &cursor, 3));
    }

    #[test]
    fn brewing_26_3_reads_the_synced_sets_and_the_default_fuel() {
        let recipes = recipes_26_3();
        let kind = ContainerKind::BrewingStand(Some(&recipes));
        let slots = vec![ItemStack::Empty; kind.slot_count()];

        // The `brewing_input` set and the `brewing_potion_inputs` tag.
        for item in [ItemKind::Stone, ItemKind::GlassBottle] {
            let mut cursor = ItemStack::new(item, 1);
            assert_eq!(
                left_click(kind, &slots, &mut cursor, 0),
                vec![(0, ItemStack::new(item, 1))]
            );
        }
        let mut cursor = ItemStack::new(ItemKind::SplashPotion, 1);
        assert!(left_click(kind, &slots, &mut cursor, 0).is_empty());

        let mut cursor = ItemStack::new(ItemKind::NetherWart, 2);
        let changed = left_click(kind, &slots, &mut cursor, 3);
        assert_eq!(changed, vec![(3, ItemStack::new(ItemKind::NetherWart, 2))]);
        let mut cursor = ItemStack::new(ItemKind::Stone, 2);
        assert!(left_click(kind, &slots, &mut cursor, 3).is_empty());

        let mut cursor = ItemStack::new(ItemKind::BlazePowder, 2);
        let changed = left_click(kind, &slots, &mut cursor, 4);
        assert_eq!(changed, vec![(4, ItemStack::new(ItemKind::BlazePowder, 2))]);
        let mut cursor = ItemStack::new(ItemKind::Stone, 2);
        assert!(left_click(kind, &slots, &mut cursor, 4).is_empty());
        assert!(!drag_slot_eligible(kind, &slots, &cursor, 4));
    }

    /// `op` with nothing carried; the changed slots in slot order.
    fn empty_handed(
        kind: ContainerKind,
        slots: &[ItemStack],
        op: ClickOperation,
    ) -> Vec<(u16, ItemStack)> {
        let mut changed = apply_click(
            kind,
            slots,
            &mut ItemStack::Empty,
            &op,
            false,
            &mut BundleClick::default(),
        );
        changed.sort_by_key(|(s, _)| *s);
        changed
    }

    fn shift_click(kind: ContainerKind, slots: &[ItemStack], slot: u16) -> Vec<(u16, ItemStack)> {
        empty_handed(
            kind,
            slots,
            ClickOperation::QuickMove(QuickMoveClick::Left { slot }),
        )
    }

    /// 26.3's smithing property sets, a few items each.
    fn smithing_recipes() -> RecipeBookState {
        let mut recipes = RecipeBookState::default();
        let ids = |kinds: &[ItemKind]| kinds.iter().map(|&kind| kind as u32).collect();
        recipes.data.item_sets = SMITHING_INPUTS
            .into_iter()
            .map(str::to_owned)
            .zip([
                ids(&[ItemKind::NetheriteUpgradeSmithingTemplate]),
                ids(&[ItemKind::DiamondSword]),
                ids(&[ItemKind::NetheriteIngot]),
            ])
            .collect();
        recipes
    }

    #[test]
    fn smithing_slots_take_what_their_property_sets_hold() {
        let recipes = smithing_recipes();
        let kind = ContainerKind::Smithing(Some(&recipes));
        let item = |kind| ItemStackData::new(kind, 1);
        assert!(kind.may_place(0, &item(ItemKind::NetheriteUpgradeSmithingTemplate)));
        assert!(!kind.may_place(0, &item(ItemKind::DiamondSword)));
        assert!(kind.may_place(1, &item(ItemKind::DiamondSword)));
        assert!(kind.may_place(2, &item(ItemKind::NetheriteIngot)));
        assert!(!kind.may_place(SMITHING_RESULT_SLOT, &item(ItemKind::NetheriteIngot)));
        // With no sets synced, the server decides.
        assert!(ContainerKind::Smithing(None).may_place(1, &item(ItemKind::Dirt)));
    }

    #[test]
    fn smithing_shift_clicks_fill_the_inputs_or_cross_the_inventory() {
        let recipes = smithing_recipes();
        let kind = ContainerKind::Smithing(Some(&recipes));
        let empty = vec![ItemStack::Empty; kind.slot_count()];
        let hotbar = kind.hotbar_menu_slot(0);
        let result = SMITHING_RESULT_SLOT as u16;
        let sword = || ItemStack::new(ItemKind::DiamondSword, 1);

        let mut slots = empty.clone();
        slots[usize::from(hotbar)] = sword();
        assert_eq!(
            shift_click(kind, &slots, hotbar),
            vec![(1, sword()), (hotbar, ItemStack::Empty)]
        );

        // A full input slot takes no more, so it crosses to the main
        // inventory instead.
        let mut slots = empty.clone();
        slots[1] = sword();
        slots[usize::from(hotbar)] = sword();
        assert_eq!(
            shift_click(kind, &slots, hotbar),
            vec![(4, sword()), (hotbar, ItemStack::Empty)]
        );

        // Taking the result uses up the inputs, which is left to the server,
        // as with the anvil's.
        let mut slots = empty;
        slots[SMITHING_RESULT_SLOT] = ItemStack::new(ItemKind::NetheriteSword, 1);
        assert!(shift_click(kind, &slots, result).is_empty());
    }

    #[test]
    fn the_beacon_takes_one_payment_item() {
        let recipes = RecipeBookState::default();
        let kind = ContainerKind::Beacon(Some(&recipes));
        assert!(kind.may_place(0, &ItemStackData::new(ItemKind::IronIngot, 1)));
        assert!(!kind.may_place(0, &ItemStackData::new(ItemKind::Dirt, 1)));

        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        let mut cursor = ItemStack::new(ItemKind::IronIngot, 5);
        let one = ItemStack::new(ItemKind::IronIngot, 1);
        assert_eq!(
            left_click(kind, &slots, &mut cursor, 0),
            vec![(0, one.clone())]
        );
        assert_eq!(cursor.count(), 4);

        let hotbar = kind.hotbar_menu_slot(0);
        let shift_from_hotbar = |slots: &mut Vec<ItemStack>, count, to| {
            let stack = ItemStack::new(ItemKind::IronIngot, count);
            slots[usize::from(hotbar)] = stack.clone();
            assert_eq!(
                shift_click(kind, slots, hotbar),
                vec![(to, stack), (hotbar, ItemStack::Empty)]
            );
        };
        shift_from_hotbar(&mut slots, 1, 0);
        shift_from_hotbar(&mut slots, 2, 1);
        slots[0] = one.clone();
        shift_from_hotbar(&mut slots, 1, 1);

        slots[usize::from(hotbar)] = ItemStack::Empty;
        let last = kind.slot_count() as u16 - 1;
        assert_eq!(
            shift_click(kind, &slots, 0),
            vec![(0, ItemStack::Empty), (last, one)]
        );
    }

    /// A stonecutter that cuts stone into stone bricks.
    fn stonecutter_recipes() -> RecipeBookState {
        let mut recipes = RecipeBookState::default();
        recipes
            .data
            .stonecutter_recipes
            .push(crate::recipe::StonecutterRecipe {
                input: crate::recipe::Ingredient::Items(vec![ItemKind::Stone as u32]),
                option_display: crate::recipe::SlotDisplay::Item(ItemKind::StoneBricks as u32),
            });
        recipes
    }

    /// Only the slots that differ go out, with their new stacks, and slots
    /// past the shorter list are left out.
    #[test]
    fn changed_slots_are_the_ones_that_differ() {
        let stone = ItemStack::new(ItemKind::Stone, 4);
        let before = vec![stone.clone(), ItemStack::Empty, stone.clone()];
        let after = vec![stone.clone(), stone.clone()];
        assert_eq!(changed_slots(&before, &after), vec![(1, stone)]);
    }

    #[test]
    fn a_double_click_never_gathers_from_the_stonecutter_result() {
        let kind = ContainerKind::Stonecutter(None);
        assert!(!kind.can_take_for_pick_all(1));
        assert!(kind.can_take_for_pick_all(0));
    }

    #[test]
    fn stonecutter_shift_clicks_fill_the_input_or_cross_the_inventory() {
        let recipes = stonecutter_recipes();
        let kind = ContainerKind::Stonecutter(Some(&recipes));
        let empty = vec![ItemStack::Empty; kind.slot_count()];
        let hotbar = kind.hotbar_menu_slot(0);
        let stone = || ItemStack::new(ItemKind::Stone, 4);
        let dirt = || ItemStack::new(ItemKind::Dirt, 4);

        let mut slots = empty.clone();
        slots[usize::from(hotbar)] = stone();
        assert_eq!(
            shift_click(kind, &slots, hotbar),
            vec![(0, stone()), (hotbar, ItemStack::Empty)]
        );

        // What no recipe takes crosses to the main inventory instead.
        let mut slots = empty.clone();
        slots[usize::from(hotbar)] = dirt();
        assert_eq!(
            shift_click(kind, &slots, hotbar),
            vec![(2, dirt()), (hotbar, ItemStack::Empty)]
        );

        // The input goes back to the player region, the first slot first.
        let mut slots = empty.clone();
        slots[0] = stone();
        assert_eq!(
            shift_click(kind, &slots, 0),
            vec![(0, ItemStack::Empty), (2, stone())]
        );

        // Taking the result uses up the input, which is left to the server.
        let mut slots = empty;
        slots[STONECUTTER_RESULT_SLOT] = ItemStack::new(ItemKind::StoneBricks, 1);
        assert!(shift_click(kind, &slots, STONECUTTER_RESULT_SLOT as u16).is_empty());
    }

    fn filled_map(count: i32, post: Option<u8>) -> ItemStack {
        ItemStack::Present(crate::world::map_data::fixtures::filled_map(count, post))
    }

    /// A map locked with a glass pane: `MapPostProcessing.LOCK` on the result.
    fn locking() -> Vec<ItemStack> {
        let kind = ContainerKind::CartographyTable;
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        slots[0] = filled_map(2, None);
        slots[1] = ItemStack::new(ItemKind::GlassPane, 3);
        slots[CARTOGRAPHY_RESULT_SLOT] = filled_map(1, Some(0));
        slots
    }

    #[test]
    fn the_cartography_slots_take_a_map_and_what_works_it() {
        let kind = ContainerKind::CartographyTable;
        let Some(map) = filled_map(1, None).as_present().cloned() else {
            panic!("a filled map");
        };
        let item = |kind| ItemStackData::new(kind, 1);
        assert!(kind.may_place(0, &map));
        assert!(!kind.may_place(0, &item(ItemKind::FilledMap)));
        assert!(!kind.may_place(0, &item(ItemKind::Paper)));
        for additional in [ItemKind::Paper, ItemKind::Map, ItemKind::GlassPane] {
            assert!(kind.may_place(1, &item(additional)));
        }
        assert!(!kind.may_place(1, &map));
        assert!(!kind.may_place(CARTOGRAPHY_RESULT_SLOT, &map));
        assert!(!kind.can_take_for_pick_all(CARTOGRAPHY_RESULT_SLOT as u16));
        assert!(kind.can_take_for_pick_all(1));
    }

    #[test]
    fn cartography_shift_clicks_route_by_what_each_slot_takes() {
        let kind = ContainerKind::CartographyTable;
        let hotbar = usize::from(kind.hotbar_menu_slot(0));
        let paper = || ItemStack::new(ItemKind::Paper, 1);
        let stone = || ItemStack::new(ItemKind::Stone, 1);

        let menu = shift_clicked(kind, &[(hotbar, filled_map(1, None))], hotbar);
        assert_eq!(menu[0], filled_map(1, None));
        let menu = shift_clicked(kind, &[(hotbar, paper())], hotbar);
        assert_eq!(menu[1], paper());
        let menu = shift_clicked(kind, &[(hotbar, stone())], hotbar);
        assert_eq!(menu[kind.inv_start()], stone());
        let menu = shift_clicked(kind, &[(1, paper())], 1);
        assert_eq!(menu[kind.inv_start()], paper());
    }

    #[test]
    fn taking_the_cartography_result_uses_up_the_inputs() {
        let kind = ContainerKind::CartographyTable;
        let mut cursor = ItemStack::Empty;
        let changed = left_click(kind, &locking(), &mut cursor, 2);
        assert_eq!(cursor, filled_map(1, None));
        assert_eq!(
            changed,
            vec![
                (0, filled_map(1, None)),
                (1, ItemStack::new(ItemKind::GlassPane, 2)),
                (2, ItemStack::Empty),
            ]
        );

        let changed = shift_click(kind, &locking(), 2);
        let last = (kind.inv_end() - 1) as u16;
        assert!(changed.contains(&(last, filled_map(1, None))));
        assert!(changed.contains(&(0, filled_map(1, None))));

        let mut cursor = ItemStack::new(ItemKind::Stone, 1);
        assert!(left_click(kind, &locking(), &mut cursor, 2).is_empty());
    }

    #[test]
    fn a_duplicated_map_is_taken_whole() {
        let kind = ContainerKind::CartographyTable;
        let mut slots = locking();
        slots[CARTOGRAPHY_ADDITIONAL_SLOT] = ItemStack::new(ItemKind::Map, 2);
        slots[CARTOGRAPHY_RESULT_SLOT] = filled_map(2, None);
        let used = vec![
            (0, filled_map(1, None)),
            (1, ItemStack::new(ItemKind::Map, 1)),
            (2, ItemStack::Empty),
        ];

        let mut cursor = ItemStack::Empty;
        let right = ClickOperation::Pickup(PickupClick::Right { slot: Some(2) });
        assert_eq!(click(kind, &slots, &mut cursor, right), used);
        assert_eq!(cursor, filled_map(2, None));

        let drop = ClickOperation::Throw(ThrowClick::Single { slot: 2 });
        assert_eq!(empty_handed(kind, &slots, drop), used);
    }

    /// The result still has its post-processing when it is compared.
    #[test]
    fn a_carried_copy_does_not_join_a_locking_result() {
        let mut cursor = filled_map(1, None);
        let changed = left_click(ContainerKind::CartographyTable, &locking(), &mut cursor, 2);
        assert!(changed.is_empty());
        assert_eq!(cursor, filled_map(1, None));
    }

    #[test]
    fn a_stuck_cartography_result_still_loses_its_post_processing() {
        let kind = ContainerKind::CartographyTable;
        let mut slots = locking();
        slots[kind.inv_start()..kind.inv_end()].fill(ItemStack::new(ItemKind::Stone, 64));
        assert_eq!(shift_click(kind, &slots, 2), vec![(2, filled_map(1, None))]);
    }

    #[test]
    fn a_creative_clone_of_the_cartography_result_is_crafted() {
        let kind = ContainerKind::CartographyTable;
        let mut cursor = ItemStack::Empty;
        let op = ClickOperation::Clone(CloneClick { slot: 2 });
        let changed = apply_click(
            kind,
            &locking(),
            &mut cursor,
            &op,
            true,
            &mut BundleClick::default(),
        );
        assert!(changed.is_empty());
        assert_eq!(cursor, filled_map(64, None));
    }

    #[test]
    fn the_stonecutter_result_takes_nothing() {
        let kind = ContainerKind::Stonecutter(None);
        let stone = ItemStackData::new(ItemKind::Stone, 1);
        assert!(kind.may_place(0, &stone));
        assert!(!kind.may_place(STONECUTTER_RESULT_SLOT, &stone));
    }

    #[test]
    fn brewing_player_shift_clicks_route_by_what_each_slot_takes() {
        let recipes = recipes_26_2();
        let kind = ContainerKind::BrewingStand(Some(&recipes));
        let empty = vec![ItemStack::Empty; kind.slot_count()];

        // Fuel ends the click once it moves, leaving the rest where it was.
        let mut slots = empty.clone();
        slots[4] = ItemStack::new(ItemKind::BlazePowder, 63);
        slots[5] = ItemStack::new(ItemKind::BlazePowder, 10);
        let changed = shift_click(kind, &slots, 5);
        assert_eq!(
            changed,
            vec![
                (4, ItemStack::new(ItemKind::BlazePowder, 64)),
                (5, ItemStack::new(ItemKind::BlazePowder, 9)),
            ]
        );

        // Bottles fill one per slot.
        let mut slots = empty.clone();
        slots[5] = ItemStack::new(ItemKind::GlassBottle, 5);
        let changed = shift_click(kind, &slots, 5);
        assert_eq!(
            changed,
            vec![
                (0, ItemStack::new(ItemKind::GlassBottle, 1)),
                (1, ItemStack::new(ItemKind::GlassBottle, 1)),
                (2, ItemStack::new(ItemKind::GlassBottle, 1)),
                (5, ItemStack::new(ItemKind::GlassBottle, 2)),
            ]
        );

        // Anything else crosses between the main inventory and the hotbar.
        let mut slots = empty;
        slots[5] = ItemStack::new(ItemKind::Dirt, 4);
        let changed = shift_click(kind, &slots, 5);
        assert_eq!(
            changed,
            vec![
                (5, ItemStack::Empty),
                (32, ItemStack::new(ItemKind::Dirt, 4))
            ]
        );
    }
    #[test]
    fn a_swap_into_a_one_item_slot_moves_what_fits() {
        let recipes = recipes_26_2();
        let kind = ContainerKind::BrewingStand(Some(&recipes));
        let hotbar = kind.hotbar_menu_slot(0);
        let mut slots = vec![ItemStack::Empty; kind.slot_count()];
        slots[usize::from(hotbar)] = ItemStack::new(ItemKind::GlassBottle, 5);
        let op = ClickOperation::Swap(crate::player::click::SwapClick {
            source_slot: 0,
            target_slot: 0,
        });
        let changed = empty_handed(kind, &slots, op);
        assert_eq!(
            changed,
            vec![
                (0, ItemStack::new(ItemKind::GlassBottle, 1)),
                (hotbar, ItemStack::new(ItemKind::GlassBottle, 4)),
            ]
        );
    }

    #[test]
    fn armor_slots_take_one_item() {
        let kind = ContainerKind::Player;
        let slots = vec![ItemStack::Empty; kind.slot_count()];
        let mut cursor = ItemStack::new(ItemKind::CarvedPumpkin, 64);
        let changed = left_click(kind, &slots, &mut cursor, 5);
        assert_eq!(
            changed,
            vec![(5, ItemStack::new(ItemKind::CarvedPumpkin, 1))]
        );
        assert_eq!(cursor.count(), 63);
    }
}
