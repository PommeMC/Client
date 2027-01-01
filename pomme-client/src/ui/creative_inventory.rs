use std::collections::HashMap;
use std::sync::OnceLock;
use std::time::Instant;

use pomme_item::components::{BlockItemStateProperties, EquipmentSlot, Equippable};
use pomme_item::defaults::ItemKindExt;
use pomme_item::{ItemStack, ItemStackData};
use pomme_registry::builtin::{DataComponentKind, ItemKind};

use super::common::{
    self, FONT_SIZE, SLOT_LABEL_COLOR, SLOT_SIZE, SLOT_STRIDE, WHITE, hit_test, push_slot, rgb,
};
use super::creative_tab_data::{
    BUILDING_BLOCKS_ITEMS, COLORED_BLOCKS_ITEMS, COMBAT_ITEMS, FOOD_AND_DRINKS_ITEMS,
    FUNCTIONAL_BLOCKS_ITEMS, INGREDIENTS_ITEMS, NATURAL_BLOCKS_ITEMS, OP_BLOCKS_ITEMS,
    REDSTONE_BLOCKS_ITEMS, SPAWN_EGGS_ITEMS, TOOLS_AND_UTILITIES_ITEMS,
};
use crate::player::click::QuickCraftKind;
use crate::player::inventory::{Inventory, item_resource_name};
use crate::player::menu_click::{self, BundleClick, ContainerKind};
use crate::renderer::PlayerPreview;
use crate::renderer::pipelines::entity_renderer::armor_render_infos;
use crate::renderer::pipelines::menu_overlay::{
    CREATIVE_TAB_SPRITES, MenuElement, SpriteId, TooltipLine,
};
use crate::world::block::item_model::ItemHolder;

const TEX_W: f32 = 195.0;
const TEX_H: f32 = 136.0;
const GRID_COLS: usize = 9;
const GRID_ROWS: usize = 5;
const GRID_ORIGIN_X: f32 = 9.0;
const GRID_ORIGIN_Y: f32 = 18.0;
const SCROLLBAR_X: f32 = 175.0;
const SCROLLBAR_TRACK_Y: f32 = 18.0;
const SCROLLBAR_TRACK_H: f32 = 112.0;
const SCROLLBAR_HANDLE_W: f32 = 12.0;
const SCROLLBAR_HANDLE_H: f32 = 15.0;
const SCROLLBAR_HANDLE_PAD: f32 = 2.0;
const SCROLLBAR_HIT_W: f32 = 14.0;
const SEARCH_BOX_X: f32 = 82.0;
const SEARCH_BOX_Y: f32 = 6.0;
const SEARCH_BOX_W: f32 = 80.0;
const SEARCH_BOX_H: f32 = 9.0;
const TAB_W: f32 = 26.0;
const TAB_H: f32 = 32.0;
const TAB_STRIDE: f32 = 27.0;
const TAB_TOP_HIT_Y: f32 = -32.0;
const TAB_BOTTOM_HIT_Y: f32 = 136.0;
const TAB_TOP_RENDER_Y: f32 = -28.0;
const TAB_BOTTOM_RENDER_Y: f32 = 132.0;
const TAB_ICON_SIZE: f32 = 16.0;
const TITLE_X: f32 = 8.0;
const TITLE_Y: f32 = 6.0;

const HOTBAR_Y: f32 = 112.0;
const INV_MAIN_Y: f32 = 54.0;
const INV_ARMOR_X: f32 = 54.0;
const INV_ARMOR_Y: f32 = 6.0;
const INV_ARMOR_COL_STRIDE: f32 = 54.0;
const INV_ARMOR_ROW_STRIDE: f32 = 27.0;
const INV_OFFHAND_X: f32 = 35.0;
const INV_OFFHAND_Y: f32 = 20.0;
const INV_TRASH_X: f32 = 173.0;
const INV_TRASH_Y: f32 = 112.0;
/// `InventoryMenu`'s slots: crafting result and grid, armour, main, hotbar,
/// offhand.
const INVENTORY_MENU_SLOTS: u16 = 46;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CreativeTab {
    BuildingBlocks,
    ColoredBlocks,
    NaturalBlocks,
    FunctionalBlocks,
    RedstoneBlocks,
    #[allow(dead_code)]
    Hotbar,
    Search,
    ToolsAndUtilities,
    Combat,
    FoodAndDrinks,
    Ingredients,
    SpawnEggs,
    OpBlocks,
    SurvivalInventory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Row {
    Top,
    Bottom,
}

enum ItemSource {
    Static(&'static [ItemKind]),
    Search,
    Empty,
}

struct TabMeta {
    row: Row,
    col: u8,
    icon: &'static str,
    title: &'static str,
    items: ItemSource,
}

impl CreativeTab {
    fn meta(self) -> TabMeta {
        match self {
            CreativeTab::BuildingBlocks => TabMeta {
                row: Row::Top,
                col: 1,
                icon: "bricks",
                title: "Building Blocks",
                items: ItemSource::Static(BUILDING_BLOCKS_ITEMS),
            },
            CreativeTab::ColoredBlocks => TabMeta {
                row: Row::Top,
                col: 2,
                icon: "cyan_wool",
                title: "Colored Blocks",
                items: ItemSource::Static(COLORED_BLOCKS_ITEMS),
            },
            CreativeTab::NaturalBlocks => TabMeta {
                row: Row::Top,
                col: 3,
                icon: "grass_block",
                title: "Natural Blocks",
                items: ItemSource::Static(NATURAL_BLOCKS_ITEMS),
            },
            CreativeTab::FunctionalBlocks => TabMeta {
                row: Row::Top,
                col: 4,
                icon: "oak_sign",
                title: "Functional Blocks",
                items: ItemSource::Static(FUNCTIONAL_BLOCKS_ITEMS),
            },
            CreativeTab::RedstoneBlocks => TabMeta {
                row: Row::Top,
                col: 5,
                icon: "redstone",
                title: "Redstone Blocks",
                items: ItemSource::Static(REDSTONE_BLOCKS_ITEMS),
            },
            CreativeTab::Hotbar => TabMeta {
                row: Row::Top,
                col: 6,
                icon: "bookshelf",
                title: "Saved Hotbars",
                items: ItemSource::Empty,
            },
            CreativeTab::Search => TabMeta {
                row: Row::Top,
                col: 7,
                icon: "compass",
                title: "Search",
                items: ItemSource::Search,
            },
            CreativeTab::ToolsAndUtilities => TabMeta {
                row: Row::Bottom,
                col: 1,
                icon: "diamond_pickaxe",
                title: "Tools & Utilities",
                items: ItemSource::Static(TOOLS_AND_UTILITIES_ITEMS),
            },
            CreativeTab::Combat => TabMeta {
                row: Row::Bottom,
                col: 2,
                icon: "netherite_sword",
                title: "Combat",
                items: ItemSource::Static(COMBAT_ITEMS),
            },
            CreativeTab::FoodAndDrinks => TabMeta {
                row: Row::Bottom,
                col: 3,
                icon: "golden_apple",
                title: "Food & Drinks",
                items: ItemSource::Static(FOOD_AND_DRINKS_ITEMS),
            },
            CreativeTab::Ingredients => TabMeta {
                row: Row::Bottom,
                col: 4,
                icon: "iron_ingot",
                title: "Ingredients",
                items: ItemSource::Static(INGREDIENTS_ITEMS),
            },
            CreativeTab::SpawnEggs => TabMeta {
                row: Row::Bottom,
                col: 5,
                icon: "creeper_spawn_egg",
                title: "Spawn Eggs",
                items: ItemSource::Static(SPAWN_EGGS_ITEMS),
            },
            CreativeTab::OpBlocks => TabMeta {
                row: Row::Bottom,
                col: 6,
                icon: "command_block",
                title: "Operator Utilities",
                items: ItemSource::Static(OP_BLOCKS_ITEMS),
            },
            CreativeTab::SurvivalInventory => TabMeta {
                row: Row::Bottom,
                col: 7,
                icon: "chest",
                title: "Survival Inventory",
                items: ItemSource::Empty,
            },
        }
    }

    /// The tab whose [`Self::id`] is `id`.
    #[cfg(feature = "test-harness")]
    pub fn from_id(id: &str) -> Option<Self> {
        shown_tabs(true).find(|tab| tab.id() == id)
    }

    /// The vanilla `creative_mode_tab` registry id.
    #[cfg(feature = "test-harness")]
    pub fn id(self) -> &'static str {
        match self {
            CreativeTab::BuildingBlocks => "building_blocks",
            CreativeTab::ColoredBlocks => "colored_blocks",
            CreativeTab::NaturalBlocks => "natural_blocks",
            CreativeTab::FunctionalBlocks => "functional_blocks",
            CreativeTab::RedstoneBlocks => "redstone_blocks",
            CreativeTab::Hotbar => "hotbar",
            CreativeTab::Search => "search",
            CreativeTab::ToolsAndUtilities => "tools_and_utilities",
            CreativeTab::Combat => "combat",
            CreativeTab::FoodAndDrinks => "food_and_drinks",
            CreativeTab::Ingredients => "ingredients",
            CreativeTab::SpawnEggs => "spawn_eggs",
            CreativeTab::OpBlocks => "op_blocks",
            CreativeTab::SurvivalInventory => "inventory",
        }
    }

    fn scrollable(self) -> bool {
        matches!(
            self.meta().items,
            ItemSource::Static(_) | ItemSource::Search
        )
    }

    fn is_inventory_tab(self) -> bool {
        matches!(self, CreativeTab::SurvivalInventory)
    }

    fn shows_title(self) -> bool {
        !self.is_inventory_tab()
    }

    fn background_sprite(self) -> SpriteId {
        match self {
            CreativeTab::Search => SpriteId::CreativeSearchBackground,
            CreativeTab::SurvivalInventory => SpriteId::CreativeInventoryBackground,
            _ => SpriteId::CreativeItemsBackground,
        }
    }

    pub fn captures_typing(self) -> bool {
        matches!(self, CreativeTab::Search)
    }
}

// `Hotbar` is kept as a variant for when saved hotbars ship.
const TABS: [CreativeTab; 12] = [
    CreativeTab::BuildingBlocks,
    CreativeTab::ColoredBlocks,
    CreativeTab::NaturalBlocks,
    CreativeTab::FunctionalBlocks,
    CreativeTab::RedstoneBlocks,
    CreativeTab::Search,
    CreativeTab::ToolsAndUtilities,
    CreativeTab::Combat,
    CreativeTab::FoodAndDrinks,
    CreativeTab::Ingredients,
    CreativeTab::SpawnEggs,
    CreativeTab::SurvivalInventory,
];

/// The tabs on show, the operator one only with `operator_tab`.
fn shown_tabs(operator_tab: bool) -> impl Iterator<Item = CreativeTab> {
    TABS.into_iter()
        .chain(operator_tab.then_some(CreativeTab::OpBlocks))
}

pub struct CreativeState {
    pub tab: CreativeTab,
    /// Vanilla `hasPermissions`: the Operator Items Tab option on for a
    /// player who can use game master blocks, which shows that tab.
    operator_tab: bool,
    /// That tab's stacks after its plain items (see [`operator_stacks`]).
    operator_stacks: Vec<ItemStack>,
    pub scroll: f32,
    pub search: crate::ui::text_edit::TextFieldState,
    /// Client-side carried stack (the item riding the cursor). Creative-only.
    pub cursor_item: ItemStack,
    /// Active click-drag distribution, if a button is held across slots.
    drag: Option<DragState>,
    /// Last left-click (slot, time) for double-click detection.
    last_left_click: Option<(u16, Instant)>,
    scroll_dragging: bool,
    /// The real inventory slot under the cursor this frame, whose bundle the
    /// caller's `BundleMouseActions` reads.
    pub hovered_slot: Option<u16>,
}

struct DragState {
    button: QuickCraftKind,
    slots: Vec<u16>,
}

impl CreativeState {
    pub fn new() -> Self {
        Self {
            tab: CreativeTab::BuildingBlocks,
            operator_tab: false,
            operator_stacks: Vec::new(),
            scroll: 0.0,
            // Vanilla search box: 50 chars.
            search: crate::ui::text_edit::TextFieldState::new(50),
            cursor_item: ItemStack::Empty,
            drag: None,
            last_left_click: None,
            scroll_dragging: false,
            hovered_slot: None,
        }
    }

    /// The search box is focused exactly while the search tab is selected.
    fn sync_search_focus(&mut self) {
        self.search
            .set_focused(matches!(self.tab, CreativeTab::Search));
    }

    /// Vanilla `selectTab`: switching tab (to or from search) resets the
    /// scroll and empties the search box.
    fn select_tab(&mut self, tab: CreativeTab) {
        self.tab = tab;
        self.scroll = 0.0;
        self.search.clear();
        self.sync_search_focus();
    }

    /// Shows the operator tab with `stacks` after its plain items, or hides
    /// it. Vanilla `tryRefreshInvalidatedTabs`: a selected tab that stops
    /// displaying gives way to the default one.
    pub fn set_operator_tab(&mut self, stacks: Option<Vec<ItemStack>>) {
        self.operator_tab = stacks.is_some();
        self.operator_stacks = stacks.unwrap_or_default();
        if !self.operator_tab && self.tab == CreativeTab::OpBlocks {
            self.select_tab(CreativeTab::BuildingBlocks);
        }
    }

    fn tabs(&self) -> impl Iterator<Item = CreativeTab> + use<> {
        shown_tabs(self.operator_tab)
    }

    /// Vanilla `init` re-selects the remembered tab, so the screen reopens on
    /// it with the search and scroll cleared.
    pub fn reopen(&mut self) {
        self.select_tab(self.tab);
    }

    /// The tab lines a real slot's tooltip gives `data` after its name, for
    /// the caller's bundle tooltip.
    pub fn tab_name_lines(&self, data: &ItemStackData) -> Vec<TooltipLine> {
        tab_name_lines(data, self.operator_tab)
    }

    /// What `ItemPickerMenu`'s slot numbering adds to a real slot in the
    /// bundle selection packet: the item tabs put their hotbar after the 45
    /// catalog slots, the inventory tab numbers as the inventory menu does.
    pub fn bundle_packet_offset(&self) -> u16 {
        if self.tab.is_inventory_tab() { 0 } else { 9 }
    }

    /// Discards the carried stack and any pending drag/double-click state.
    /// Must run whenever the screen closes, or a stale drag would re-commit on
    /// reopen.
    pub fn reset_interaction(&mut self) {
        self.cursor_item = ItemStack::Empty;
        self.drag = None;
        self.last_left_click = None;
        self.hovered_slot = None;
    }
}

impl Default for CreativeState {
    fn default() -> Self {
        Self::new()
    }
}

pub enum CreativeAction {
    None,
    /// Set a real player-inventory slot to the given stack (creative set-slot).
    SetSlot(u16, ItemStack),
    /// Set several slots at once (drag distribution).
    SetSlots(Vec<(u16, ItemStack)>),
    /// Drop an item stack into the world (creative mode drop via slot -1).
    DropItem(ItemStack),
    /// Drop from a real inventory slot: updates the slot and drops the stack
    /// into the world.
    DropSlot {
        slot: u16,
        dropped: ItemStack,
        remaining: ItemStack,
    },
}

/// The panel's placement, for [`super::effects_in_inventory`].
pub fn panel(screen_w: f32, screen_h: f32, gs: f32) -> super::container::Panel {
    let (scale, ox, oy) = panel_layout(screen_w, screen_h, gs);
    super::container::Panel {
        scale,
        ox,
        oy,
        w: TEX_W * scale,
        h: TEX_H * scale,
    }
}

/// Panel scale and top-left origin, centered on screen.
fn panel_layout(screen_w: f32, screen_h: f32, gs: f32) -> (f32, f32, f32) {
    let scale = gs.min(screen_w / TEX_W).min(screen_h / TEX_H);
    (
        scale,
        (screen_w - TEX_W * scale) / 2.0,
        (screen_h - TEX_H * scale) / 2.0,
    )
}

pub fn player_preview(
    state: &CreativeState,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    inventory: &Inventory,
    gs: f32,
) -> Option<PlayerPreview> {
    if !state.tab.is_inventory_tab() {
        return None;
    }

    let (scale, ox, oy) = panel_layout(screen_w, screen_h, gs);
    Some(PlayerPreview {
        // Vanilla CreativeModeInventoryScreen inventory-tab bounds:
        // left+73, top+6 through left+105, top+49, with entity size 20.
        rect: [
            ox + 73.0 * scale,
            oy + 6.0 * scale,
            32.0 * scale,
            43.0 * scale,
        ],
        gui_scale: scale,
        model_scale: 20.0,
        cursor,
        armor: armor_render_infos(inventory.armor_slots()),
    })
}

/// Vanilla `ItemPickerMenu.subtractInputFromScroll`: one unit of wheel input
/// moves one row.
fn subtract_input_from_scroll(scroll: f32, input: f32, rows: usize) -> f32 {
    (scroll - input / rows as f32).clamp(0.0, 1.0)
}

/// Vanilla `ItemPickerMenu.calculateRowCount`: the rows past the visible five.
fn hidden_rows(items: usize) -> usize {
    items.div_ceil(GRID_COLS).saturating_sub(GRID_ROWS)
}

/// Vanilla `getRowIndexForScroll`: the first row shown.
fn first_row(scroll: f32, rows: usize) -> usize {
    (scroll * rows as f32).round() as usize
}

/// The rows `items` can scroll through on the selected tab.
fn scrollable_rows(state: &CreativeState, items: usize) -> usize {
    if state.tab.scrollable() {
        hidden_rows(items)
    } else {
        0
    }
}

/// The first catalog row the screen shows.
#[cfg(feature = "test-harness")]
pub fn scroll_row(state: &CreativeState) -> usize {
    first_row(
        state.scroll,
        scrollable_rows(state, visible_items(state).len()),
    )
}

#[allow(clippy::too_many_arguments)]
pub fn build_creative_inventory(
    elements: &mut Vec<MenuElement>,
    state: &mut CreativeState,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    clicked: bool,
    middle_clicked: bool,
    right_clicked: bool,
    scroll_delta: f32,
    events: &[crate::ui::text_edit::TextInputEvent],
    chat_key: bool,
    hotbar_swap: Option<u8>,
    swap_offhand: bool,
    drop: Option<bool>,
    can_drop: bool,
    inventory: &Inventory,
    registries: &crate::net::registry_holder::RegistryHolder,
    gs: f32,
    advanced_tooltips: bool,
    left_held: bool,
    right_held: bool,
    cursor_moved: bool,
    shift: bool,
    text_width_fn: &dyn Fn(&str, f32) -> f32,
    mut effects: Vec<MenuElement>,
    bundle: &mut BundleClick,
) -> CreativeAction {
    // Vanilla creative keyPressed: T on a non-search tab jumps to the search
    // tab without typing the character (`ignoreTextInput`).
    let jumped_to_search = chat_key && !matches!(state.tab, CreativeTab::Search);
    if jumped_to_search {
        state.select_tab(CreativeTab::Search);
    }

    // Hovered-slot hotbar swap (vanilla checkHotbarKeyPressed / the creative
    // slotClicked SWAP branch). The search tab only swaps on digits; F types.
    let swap_target: Option<u16> = if state.cursor_item.is_present() {
        None
    } else {
        let hotbar = hotbar_swap.map(|i| crate::player::inventory::HOTBAR_START as u16 + i as u16);
        if matches!(state.tab, CreativeTab::Search) {
            hotbar
        } else {
            swap_offhand
                .then_some(crate::player::inventory::OFFHAND as u16)
                .or(hotbar)
        }
    };
    let mut swap_consumed_digit = false;

    let (scale, ox, oy) = panel_layout(screen_w, screen_h, gs);
    let inv_w = TEX_W * scale;
    let inv_h = TEX_H * scale;

    super::container::push_transparent_background(elements, screen_w, screen_h);

    draw_tabs(elements, state, ox, oy, scale, false);

    elements.push(MenuElement::Image {
        x: ox,
        y: oy,
        w: inv_w,
        h: inv_h,
        sprite: state.tab.background_sprite(),
        tint: WHITE,
    });

    let mut action = CreativeAction::None;

    let tab_hit = tab_hit_test(state, ox, oy, scale, cursor, clicked);
    if let Some(new_tab) = tab_hit
        && new_tab != state.tab
    {
        state.select_tab(new_tab);
    }

    draw_tabs(elements, state, ox, oy, scale, true);
    elements.push(MenuElement::PictureInPicture);
    elements.append(&mut effects);

    if state.tab.shows_title() {
        elements.push(MenuElement::TextFlat {
            x: ox + TITLE_X * scale,
            y: oy + TITLE_Y * scale,
            text: state.tab.meta().title.into(),
            scale: FONT_SIZE * scale,
            color: SLOT_LABEL_COLOR,
        });
    }

    let size = SLOT_SIZE * scale;
    let tt = TooltipCtx {
        registries,
        cursor,
        screen_w,
        screen_h,
        gs,
        advanced: advanced_tooltips,
        clicked,
        right_clicked,
        carrying: state.cursor_item.is_present(),
        operator_tab: state.operator_tab,
    };

    // Vanilla previews a drag only once it covers two slots, and leaves a
    // one-slot drag's slot undrawn.
    let drag_preview: Option<DragPreview> = match (&state.drag, &state.cursor_item) {
        (Some(drag), ItemStack::Present(carried)) if drag.slots.len() > 1 => {
            Some(compute_drag_preview(carried, drag, inventory))
        }
        _ => None,
    };
    let preview_map = match (&state.drag, &drag_preview) {
        (Some(drag), _) if drag.slots.len() == 1 => {
            HashMap::from([(drag.slots[0], ItemStack::Empty)])
        }
        (_, Some(preview)) => preview.slots.clone(),
        _ => HashMap::new(),
    };
    let preview_map = &preview_map;

    let real_hit: Option<SlotHit> = if state.tab.is_inventory_tab() {
        draw_inventory_layout(elements, ox, oy, scale, inventory, &tt, preview_map)
    } else {
        let items = visible_items(state);
        let scrollable = state.tab.scrollable();
        let max_scroll_rows = scrollable_rows(state, items.len());

        let mut grid_clicked = clicked;
        if scrollable && max_scroll_rows > 0 {
            // Vanilla `mouseScrolled` takes the wheel anywhere on the screen.
            state.scroll = subtract_input_from_scroll(state.scroll, scroll_delta, max_scroll_rows);
            if update_scroll_drag(state, ox, oy, scale, cursor, clicked, left_held) {
                grid_clicked = false;
            }
        } else {
            state.scroll = 0.0;
            state.scroll_dragging = false;
        }

        let scroll_row_offset = first_row(state.scroll, max_scroll_rows);
        let item_offset = scroll_row_offset * GRID_COLS;

        if matches!(state.tab, CreativeTab::Search) {
            draw_search_box(elements, &state.search, ox, oy, scale, text_width_fn);
        }

        for row in 0..GRID_ROWS {
            for col in 0..GRID_COLS {
                let global_idx = item_offset + row * GRID_COLS + col;
                let item = items.get(global_idx).cloned().unwrap_or(ItemStack::Empty);
                let (slot_x, slot_y) = slot_xy(
                    ox,
                    oy,
                    scale,
                    GRID_ORIGIN_X + col as f32 * SLOT_STRIDE,
                    GRID_ORIGIN_Y + row as f32 * SLOT_STRIDE,
                );
                let hovered = push_slot(elements, slot_x, slot_y, size, scale, cursor, &item, None);
                if hovered {
                    let tab_names = matches!(state.tab, CreativeTab::Search);
                    push_item_tooltip(elements, &item, &tt, tab_names);
                    if let Some(target) = swap_target
                        && matches!(action, CreativeAction::None)
                        && let ItemStack::Present(data) = &item
                    {
                        // Vanilla creative slotClicked SWAP: the target slot
                        // gets a full stack of the display item.
                        action = CreativeAction::SetSlot(
                            target,
                            stack_with_count(data, data.kind.max_stack_size()),
                        );
                        swap_consumed_digit = hotbar_swap.is_some();
                    } else if let Some(whole_stack) = drop
                        && can_drop
                        && matches!(action, CreativeAction::None)
                        && state.cursor_item.is_empty()
                        && let ItemStack::Present(data) = &item
                    {
                        let count = if whole_stack {
                            data.kind.max_stack_size()
                        } else {
                            1
                        };
                        action = CreativeAction::DropItem(stack_with_count(data, count));
                    } else if middle_clicked
                        && state.cursor_item.is_empty()
                        && let ItemStack::Present(data) = &item
                    {
                        state.cursor_item = stack_with_count(data, data.kind.max_stack_size());
                    } else if grid_clicked || right_clicked {
                        match std::mem::replace(&mut state.cursor_item, ItemStack::Empty) {
                            ItemStack::Present(mut carried) => {
                                if right_clicked {
                                    carried.count -= 1;
                                    if carried.count > 0 {
                                        state.cursor_item = ItemStack::Present(carried);
                                    }
                                } else if let ItemStack::Present(clicked) = &item
                                    && carried.is_same_item_and_components(clicked)
                                {
                                    // A different item or an empty cell
                                    // discards the carried stack.
                                    let max = carried.kind.max_stack_size();
                                    if shift {
                                        carried.count = max;
                                    } else if carried.count < max {
                                        carried.count += 1;
                                    }
                                    state.cursor_item = ItemStack::Present(carried);
                                }
                            }
                            ItemStack::Empty => {
                                if let ItemStack::Present(data) = &item {
                                    let count = if shift {
                                        data.kind.max_stack_size()
                                    } else {
                                        data.count
                                    };
                                    state.cursor_item = stack_with_count(data, count);
                                }
                            }
                        }
                    }
                }
            }
        }

        let hit = draw_player_hotbar(elements, ox, oy, scale, inventory, &tt, preview_map);

        if scrollable {
            draw_scrollbar(elements, ox, oy, scale, state.scroll, max_scroll_rows == 0);
        }
        hit
    };

    state.hovered_slot = real_hit
        .as_ref()
        .map(|hit| hit.slot)
        .filter(|&slot| slot != SLOT_TRASH);

    // Real-slot clicks and click-drag distribution.
    let held = [left_held, right_held];
    if let Some(drag) = &mut state.drag {
        if !extend_drag(
            drag,
            held,
            cursor_moved,
            &real_hit,
            &state.cursor_item,
            inventory,
        ) {
            if drag.slots.len() <= 1 {
                // A drag over one slot is a click on it (vanilla
                // `quickCraftToSlots`), and one over none clicks the slot under
                // the cursor (vanilla `mouseReleased`).
                let button = drag.button;
                let covered = drag.slots.first().copied();
                let quick = covered.is_none() && shift;
                let target = covered.or(real_hit.as_ref().map(|hit| hit.slot));
                state.drag = None;
                match target {
                    Some(SLOT_TRASH) => action = trash_click(state, quick),
                    Some(slot) => {
                        action = click_slot(state, inventory, slot, button, quick, bundle);
                    }
                    None => {}
                }
            } else {
                // Released: commit the split and keep the remainder on the
                // cursor.
                if let Some(preview) = &drag_preview {
                    if let ItemStack::Present(carried) = state.cursor_item.clone() {
                        state.cursor_item = stack_with_count(&carried, preview.remainder);
                    }
                    let items: Vec<(u16, ItemStack)> =
                        preview.slots.iter().map(|(k, v)| (*k, v.clone())).collect();
                    if !items.is_empty() {
                        action = CreativeAction::SetSlots(items);
                    }
                }
                state.drag = None;
            }
        }
    } else if let Some(hit) = &real_hit
        && let Some(kind) = hit.click
    {
        let double = matches!(kind, QuickCraftKind::Left)
            && super::container::double_click(&mut state.last_left_click, hit.slot);
        if hit.slot == SLOT_TRASH {
            action = trash_click(state, shift);
        } else if double && !shift && state.cursor_item.is_present() {
            let items = double_click_gather(state, inventory);
            if !items.is_empty() {
                action = CreativeAction::SetSlots(items);
            }
        } else if state.cursor_item.is_present() {
            // Vanilla `mouseClicked` starts the drag with no slots; its
            // `mouseDragged` runs later in the same frame, so a press while
            // the cursor moves covers the slot at once.
            let mut started = DragState {
                button: kind,
                slots: Vec::new(),
            };
            extend_drag(
                &mut started,
                held,
                cursor_moved,
                &real_hit,
                &state.cursor_item,
                inventory,
            );
            state.drag = Some(started);
        } else {
            action = click_slot(state, inventory, hit.slot, kind, shift, bundle);
        }
    }

    // Drop item from a hovered real slot (vanilla sends SetCreativeModeSlot
    // with slot -1 via handleCreativeModeItemDrop).
    if let Some(whole_stack) = drop
        && can_drop
        && matches!(action, CreativeAction::None)
        && state.drag.is_none()
        && state.cursor_item.is_empty()
        && let Some(hit) = &real_hit
        && hit.slot != SLOT_TRASH
    {
        let hovered_item = inventory.slot(hit.slot as usize);
        if let ItemStack::Present(data) = hovered_item {
            let (dropped, remaining) = split_for_drop(data, whole_stack);
            action = CreativeAction::DropSlot {
                slot: hit.slot,
                dropped,
                remaining,
            };
        }
    }

    // Keyboard hotbar swap on a hovered real slot (vanilla routes it through
    // AbstractContainerScreen.checkHotbarKeyPressed → inventoryMenu SWAP).
    if let Some(target) = swap_target
        && matches!(action, CreativeAction::None)
        && state.drag.is_none()
        && let Some(hit) = &real_hit
        && hit.slot != SLOT_TRASH
        && hit.slot != target
    {
        bundle.unselected = Some(hit.slot);
        let hovered_item = inventory.slot(hit.slot as usize).clone();
        let target_item = inventory.slot(target as usize).clone();
        let placeable = match &target_item {
            ItemStack::Present(d) => may_place(hit.slot, d),
            ItemStack::Empty => true,
        };
        if placeable && (hovered_item.is_present() || target_item.is_present()) {
            action =
                CreativeAction::SetSlots(vec![(hit.slot, target_item), (target, hovered_item)]);
            swap_consumed_digit = hotbar_swap.is_some();
        }
    }

    if state.tab.captures_typing() && !jumped_to_search {
        // A digit consumed by a swap must not type (vanilla ignoreTextInput).
        let skip_digit = swap_consumed_digit
            .then(|| hotbar_swap.map(|i| char::from(b'1' + i)))
            .flatten();
        let mut clipboard = crate::ui::text_edit::SystemClipboard;
        let inner_w = SEARCH_BOX_W * scale;
        let fs = FONT_SIZE * scale;
        let wf = |t: &str| text_width_fn(t, fs);
        let before = state.search.value().to_owned();
        for ev in events {
            if let crate::ui::text_edit::TextInputEvent::Char(c) = ev
                && Some(*c) == skip_digit
            {
                continue;
            }
            state.search.handle(ev, &mut clipboard, inner_w, &wf);
        }
        // Vanilla `refreshSearchResults` scrolls back to the top.
        if state.search.value() != before {
            state.scroll = 0.0;
        }
    }

    push_tab_tooltip(elements, state, ox, oy, scale, &tt);

    let outside = !hit_test(cursor, [ox, oy, inv_w, inv_h]);
    if (clicked || right_clicked)
        && outside
        && tab_hit.is_none()
        && matches!(action, CreativeAction::None)
        && can_drop
        && let ItemStack::Present(carried) = &state.cursor_item
    {
        // The survival-inventory tab throws the whole carried stack for
        // either button; the item tabs split one off on a right click
        // (`slotClicked`'s INVENTORY branch vs its outside-click tail).
        let whole_stack = clicked || matches!(state.tab, CreativeTab::SurvivalInventory);
        let (dropped, remaining) = split_for_drop(carried, whole_stack);
        state.cursor_item = remaining;
        action = CreativeAction::DropItem(dropped);
    }

    // Draw the carried item on the cursor; while dragging, show the remainder.
    let cursor_stack = match (state.drag.is_some(), &state.cursor_item, &drag_preview) {
        (true, ItemStack::Present(carried), Some(preview)) => {
            stack_with_count(carried, preview.remainder)
        }
        _ => state.cursor_item.clone(),
    };
    if let ItemStack::Present(data) = &cursor_stack {
        common::push_item_icon(
            elements,
            cursor.0 - size / 2.0,
            cursor.1 - size / 2.0,
            size,
            scale,
            data,
        );
    }

    action
}

/// The stack a drop throws and what stays behind: all of it, or one.
fn split_for_drop(stack: &ItemStackData, whole_stack: bool) -> (ItemStack, ItemStack) {
    if whole_stack || stack.count <= 1 {
        return (ItemStack::Present(stack.clone()), ItemStack::Empty);
    }
    let mut remaining = stack.clone();
    remaining.count -= 1;
    (stack_with_count(stack, 1), ItemStack::Present(remaining))
}

/// What the harness can hover: in an item tab, a hotbar slot (36-44) or a
/// catalog cell counted from the top-left at the current scroll; any tab's
/// button; or the inventory tab's trash slot.
#[cfg(any(test, feature = "test-harness"))]
pub enum HoverTarget {
    Hotbar(u16),
    Catalog(usize),
    Tab(CreativeTab),
    Trash,
}

/// The screen centre of `target`, laid out as `build_creative_inventory`
/// draws it.
#[cfg(any(test, feature = "test-harness"))]
pub fn slot_center(
    state: &CreativeState,
    target: HoverTarget,
    offset: [f32; 2],
    screen_w: f32,
    screen_h: f32,
    gs: f32,
) -> Result<(f32, f32), String> {
    let (scale, ox, oy) = panel_layout(screen_w, screen_h, gs);
    let (x, y) = match target {
        HoverTarget::Tab(tab) => {
            let [x, y, w, h] = tab_hit_rect(tab, ox, oy, scale);
            return Ok((
                x + w / 2.0 + offset[0] * scale,
                y + h / 2.0 + offset[1] * scale,
            ));
        }
        HoverTarget::Trash if state.tab.is_inventory_tab() => (INV_TRASH_X, INV_TRASH_Y),
        HoverTarget::Trash => return Err("the trash slot is on the inventory tab".into()),
        // The inventory tab lays out every slot of the inventory menu but the
        // crafting ones.
        HoverTarget::Hotbar(slot @ 5..=8) if state.tab.is_inventory_tab() => {
            inventory_tab_armor_xy(usize::from(slot - SLOT_ARMOR_BASE))
        }
        HoverTarget::Hotbar(slot @ 9..=35) if state.tab.is_inventory_tab() => {
            inventory_tab_main_xy(usize::from(slot - SLOT_MAIN_BASE))
        }
        HoverTarget::Hotbar(SLOT_OFFHAND) if state.tab.is_inventory_tab() => {
            (INV_OFFHAND_X, INV_OFFHAND_Y)
        }
        HoverTarget::Catalog(_) if state.tab.is_inventory_tab() => {
            return Err("the inventory tab has no catalog".into());
        }
        HoverTarget::Hotbar(slot @ 36..=44) => {
            (GRID_ORIGIN_X + f32::from(slot - 36) * SLOT_STRIDE, HOTBAR_Y)
        }
        HoverTarget::Hotbar(slot) => return Err(format!("slot {slot} isn't on this tab")),
        HoverTarget::Catalog(cell) if cell < GRID_COLS * GRID_ROWS => (
            GRID_ORIGIN_X + (cell % GRID_COLS) as f32 * SLOT_STRIDE,
            GRID_ORIGIN_Y + (cell / GRID_COLS) as f32 * SLOT_STRIDE,
        ),
        HoverTarget::Catalog(cell) => return Err(format!("catalog cell {cell} isn't on screen")),
    };
    Ok(slot_xy(
        ox,
        oy,
        scale,
        x + 0.5 * SLOT_STRIDE + offset[0],
        y + 0.5 * SLOT_STRIDE + offset[1],
    ))
}

fn tab_sprite(row: Row, col: u8, selected: bool) -> SpriteId {
    let r = if matches!(row, Row::Top) { 0 } else { 1 };
    let s = if selected { 1 } else { 0 };
    let c = (col.clamp(1, 7) - 1) as usize;
    CREATIVE_TAB_SPRITES[r][s][c]
}

fn tab_x(col: u8, scale: f32, ox: f32) -> f32 {
    let local = if col >= 6 {
        TEX_W - TAB_STRIDE * (8.0 - col as f32) + 1.0
    } else {
        (col as f32 - 1.0) * TAB_STRIDE
    };
    ox + local * scale
}

fn draw_tabs(
    elements: &mut Vec<MenuElement>,
    state: &CreativeState,
    ox: f32,
    oy: f32,
    scale: f32,
    selected_pass: bool,
) {
    let tab_w = TAB_W * scale;
    let tab_h = TAB_H * scale;
    let icon_size = TAB_ICON_SIZE * scale;
    for tab in state.tabs() {
        let selected = state.tab == tab;
        if selected != selected_pass {
            continue;
        }
        let meta = tab.meta();
        let x = tab_x(meta.col, scale, ox);
        let (render_y_off, icon_y_off) = match meta.row {
            Row::Top => (TAB_TOP_RENDER_Y, 9.0),
            Row::Bottom => (TAB_BOTTOM_RENDER_Y, 7.0),
        };
        let render_y = oy + render_y_off * scale;
        elements.push(MenuElement::Image {
            x,
            y: render_y,
            w: tab_w,
            h: tab_h,
            sprite: tab_sprite(meta.row, meta.col, selected),
            tint: WHITE,
        });
        elements.push(MenuElement::ItemIcon {
            x: x + (tab_w - icon_size) / 2.0,
            y: render_y + icon_y_off * scale,
            w: icon_size,
            h: icon_size,
            item_name: meta.icon.into(),
            item_stack: None,
            owner: Some(ItemHolder::RIGHT_HANDED),
            item_tints: Vec::new(),
            tint: WHITE,
        });
    }
}

fn tab_hit_test(
    state: &CreativeState,
    ox: f32,
    oy: f32,
    scale: f32,
    cursor: (f32, f32),
    clicked: bool,
) -> Option<CreativeTab> {
    if !clicked {
        return None;
    }
    state
        .tabs()
        .find(|&tab| hit_test(cursor, tab_hit_rect(tab, ox, oy, scale)))
}

/// `tab`'s clickable box: `[x, y, w, h]` on screen.
fn tab_hit_rect(tab: CreativeTab, ox: f32, oy: f32, scale: f32) -> [f32; 4] {
    let meta = tab.meta();
    let hit_y = match meta.row {
        Row::Top => TAB_TOP_HIT_Y,
        Row::Bottom => TAB_BOTTOM_HIT_Y,
    };
    [
        tab_x(meta.col, scale, ox),
        oy + hit_y * scale,
        TAB_W * scale,
        TAB_H * scale,
    ]
}

fn slot_xy(ox: f32, oy: f32, scale: f32, sx: f32, sy: f32) -> (f32, f32) {
    (ox + sx * scale, oy + sy * scale)
}

fn item_or_empty(slots: &[ItemStack], idx: usize) -> ItemStack {
    slots.get(idx).cloned().unwrap_or(ItemStack::Empty)
}

struct TooltipCtx<'a> {
    registries: &'a crate::net::registry_holder::RegistryHolder,
    cursor: (f32, f32),
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    advanced: bool,
    clicked: bool,
    right_clicked: bool,
    carrying: bool,
    operator_tab: bool,
}

/// A hovered real slot, plus which button (if any) was just pressed on it.
struct SlotHit {
    slot: u16,
    click: Option<QuickCraftKind>,
}

/// Pending click-drag distribution: the stack each covered slot would receive
/// and the count left on the cursor.
struct DragPreview {
    slots: HashMap<u16, ItemStack>,
    remainder: i32,
}

const TOOLTIP_TAB_COLOR: [f32; 4] = rgb(0x5555FF);

/// The titles of the shown tabs holding `kind`.
fn tabs_containing(kind: ItemKind, operator_tab: bool) -> &'static [&'static str] {
    type Index = HashMap<ItemKind, Vec<&'static str>>;
    static INDEX: [OnceLock<Index>; 2] = [OnceLock::new(), OnceLock::new()];
    static EMPTY: &[&str] = &[];
    INDEX[usize::from(operator_tab)]
        .get_or_init(|| {
            let mut map = Index::new();
            for tab in shown_tabs(operator_tab) {
                let meta = tab.meta();
                if let ItemSource::Static(list) = meta.items {
                    for &k in list {
                        map.entry(k).or_default().push(meta.title);
                    }
                }
            }
            map
        })
        .get(&kind)
        .map(Vec::as_slice)
        .unwrap_or(EMPTY)
}

/// `CreativeModeInventoryScreen.getTooltipFromContainerItem`: the stack's
/// tooltip, with the tabs holding it after its name unless `tab_names` is
/// off (a catalog slot in a category tab).
// TODO: the search tab's matching item tags, which follow the name there.
fn build_item_tooltip_lines(
    data: &ItemStackData,
    registries: &crate::net::registry_holder::RegistryHolder,
    advanced: bool,
    tab_names: bool,
    operator_tab: bool,
) -> Vec<TooltipLine> {
    let mut lines = super::chat::stack_tooltip_lines(data, registries, advanced);
    if tab_names && !lines.is_empty() {
        lines.splice(1..1, tab_name_lines(data, operator_tab));
    }
    lines
}

/// The shown tabs holding `data`, a line each. The tabs hold default stacks,
/// so one with components set is in none of them.
fn tab_name_lines(data: &ItemStackData, operator_tab: bool) -> Vec<TooltipLine> {
    if data.component_patch.iter().next().is_some() {
        return Vec::new();
    }
    tabs_containing(data.kind, operator_tab)
        .iter()
        .map(|&title| TooltipLine::new(title.to_string(), TOOLTIP_TAB_COLOR))
        .collect()
}

fn push_item_tooltip(
    elements: &mut Vec<MenuElement>,
    item: &ItemStack,
    tt: &TooltipCtx,
    tab_names: bool,
) {
    if tt.carrying {
        return;
    }
    if let ItemStack::Present(data) = item {
        elements.push(MenuElement::TooltipLines {
            x: tt.cursor.0,
            y: tt.cursor.1,
            lines: build_item_tooltip_lines(
                data,
                tt.registries,
                tt.advanced,
                tab_names,
                tt.operator_tab,
            ),
            scale: FONT_SIZE * tt.gs,
            screen_w: tt.screen_w,
            screen_h: tt.screen_h,
        });
    }
}

fn push_tab_tooltip(
    elements: &mut Vec<MenuElement>,
    state: &CreativeState,
    ox: f32,
    oy: f32,
    scale: f32,
    tt: &TooltipCtx,
) {
    if tt.carrying {
        return;
    }
    let inset_w = 21.0 * scale;
    let inset_h = 27.0 * scale;
    for tab in state.tabs() {
        let meta = tab.meta();
        let x = tab_x(meta.col, scale, ox);
        let hit_y_off = match meta.row {
            Row::Top => TAB_TOP_HIT_Y,
            Row::Bottom => TAB_BOTTOM_HIT_Y,
        };
        let inset_x = x + 3.0 * scale;
        let inset_y = oy + hit_y_off * scale + 3.0 * scale;
        if hit_test(tt.cursor, [inset_x, inset_y, inset_w, inset_h]) {
            common::push_tooltip(
                elements,
                tt.cursor,
                tt.screen_w,
                tt.screen_h,
                tt.gs,
                meta.title,
            );
            return;
        }
    }
}

/// Reports the hovered slot (and which button, if any, was just pressed) so the
/// caller can drive clicks and drag accumulation. Returns for empty slots too.
#[allow(clippy::too_many_arguments)]
fn slot_with_tooltip(
    elements: &mut Vec<MenuElement>,
    x: f32,
    y: f32,
    size: f32,
    scale: f32,
    item: &ItemStack,
    empty_sprite: Option<SpriteId>,
    tt: &TooltipCtx,
    slot_num: Option<u16>,
) -> Option<SlotHit> {
    let hovered = push_slot(elements, x, y, size, scale, tt.cursor, item, empty_sprite);
    if hovered {
        // A bundle in a real slot gets its own tooltip, from the caller.
        let bundle =
            slot_num.is_some() && item.as_present().is_some_and(crate::ui::bundle::is_bundle);
        if !bundle {
            push_item_tooltip(elements, item, tt, true);
        }
        if let Some(slot) = slot_num {
            let click = if tt.clicked {
                Some(QuickCraftKind::Left)
            } else if tt.right_clicked {
                Some(QuickCraftKind::Right)
            } else {
                None
            };
            return Some(SlotHit { slot, click });
        }
    }
    None
}

/// Vanilla `slotClicked` on the destroy slot.
fn trash_click(state: &mut CreativeState, quick: bool) -> CreativeAction {
    if quick {
        CreativeAction::SetSlots(
            (0..INVENTORY_MENU_SLOTS)
                .map(|slot| (slot, ItemStack::Empty))
                .collect(),
        )
    } else {
        state.cursor_item = ItemStack::Empty;
        CreativeAction::None
    }
}

/// Vanilla `slotClicked` on a real slot: `inventoryMenu.clicked`, bundles and
/// all, whose changed slots `broadcastChanges` sends. An item tab's quick-move
/// empties the slot instead (`ItemPickerMenu.quickMoveStack`).
fn click_slot(
    state: &mut CreativeState,
    inventory: &Inventory,
    slot: u16,
    kind: QuickCraftKind,
    quick: bool,
    bundle: &mut BundleClick,
) -> CreativeAction {
    if quick {
        bundle.unselected = Some(slot);
        if !state.tab.is_inventory_tab() {
            return if inventory.slot(slot as usize).is_present() {
                CreativeAction::SetSlot(slot, ItemStack::Empty)
            } else {
                CreativeAction::None
            };
        }
    }
    let changed = menu_click::apply_click(
        ContainerKind::Player,
        inventory.slots(),
        &mut state.cursor_item,
        &super::container::slot_click(&kind, slot, quick),
        true,
        bundle,
    );
    if changed.is_empty() {
        CreativeAction::None
    } else {
        CreativeAction::SetSlots(changed)
    }
}

/// A copy of `item` at `count`, or `Empty` when `count` drops to zero or below.
fn stack_with_count(item: &ItemStackData, count: i32) -> ItemStack {
    if count > 0 {
        let mut s = item.clone();
        s.count = count;
        ItemStack::Present(s)
    } else {
        ItemStack::Empty
    }
}

/// Double-click gather: fill the carried stack to its max by pulling matching
/// items from the real player inventory (partial stacks first, then full),
/// matching vanilla `PICKUP_ALL`. Returns the drained slots.
fn double_click_gather(state: &mut CreativeState, inventory: &Inventory) -> Vec<(u16, ItemStack)> {
    let ItemStack::Present(mut carried) = state.cursor_item.clone() else {
        return Vec::new();
    };
    let max = carried.kind.max_stack_size();
    let mut changed: HashMap<u16, ItemStack> = HashMap::new();
    for pass in 0..2 {
        for slot in SLOT_MAIN_BASE..=SLOT_OFFHAND {
            if carried.count >= max {
                break;
            }
            let existing = match changed.get(&slot) {
                Some(ItemStack::Present(d)) => d.clone(),
                Some(ItemStack::Empty) => continue,
                None => match inventory.slot(slot as usize) {
                    ItemStack::Present(d) => d.clone(),
                    ItemStack::Empty => continue,
                },
            };
            if !carried.is_same_item_and_components(&existing) {
                continue;
            }
            if pass == 0 && existing.count >= existing.kind.max_stack_size() {
                continue;
            }
            let take = (max - carried.count).min(existing.count);
            carried.count += take;
            changed.insert(slot, stack_with_count(&existing, existing.count - take));
        }
    }
    state.cursor_item = ItemStack::Present(carried);
    changed.into_iter().collect()
}

/// Vanilla `ArmorSlot.mayPlace`: armor slots only accept items whose
/// Equippable component targets that slot; anything goes elsewhere.
fn may_place(slot_num: u16, item: &ItemStackData) -> bool {
    // Vanilla InventoryMenu.SLOT_IDS: armor menu slots 5..=8 are head..feet.
    let required = match slot_num {
        5 => EquipmentSlot::Head,
        6 => EquipmentSlot::Chest,
        7 => EquipmentSlot::Legs,
        8 => EquipmentSlot::Feet,
        _ => return true,
    };
    pomme_item::defaults::component::<Equippable>(item.kind).is_some_and(|e| e.slot == required)
}

/// A drag can cover a slot only if the item may go there and the slot is empty
/// or holds the same item as the carried stack.
fn drag_slot_eligible(carried: &ItemStackData, inventory: &Inventory, slot_num: u16) -> bool {
    if !may_place(slot_num, carried) {
        return false;
    }
    match inventory.slot(slot_num as usize) {
        ItemStack::Empty => true,
        ItemStack::Present(existing) => carried.is_same_item_and_components(existing),
    }
}

/// Vanilla `mouseDragged`: on a frame the cursor moved with the drag's button
/// held (`held` is left then right), the hovered slot joins it if eligible
/// and items remain to share. Returns whether the button is still held.
fn extend_drag(
    drag: &mut DragState,
    held: [bool; 2],
    cursor_moved: bool,
    hit: &Option<SlotHit>,
    cursor_item: &ItemStack,
    inventory: &Inventory,
) -> bool {
    let held = match drag.button {
        QuickCraftKind::Left => held[0],
        QuickCraftKind::Right => held[1],
    };
    if held
        && cursor_moved
        && let Some(hit) = hit
        && hit.slot != SLOT_TRASH
        && let ItemStack::Present(carried) = cursor_item
        && !drag.slots.contains(&hit.slot)
        && carried.count as usize > drag.slots.len()
        && drag_slot_eligible(carried, inventory, hit.slot)
    {
        drag.slots.push(hit.slot);
    }
    held
}

/// Distribute the carried stack across the dragged slots: left splits it
/// evenly, right places one each. Returns each slot's resulting stack and the
/// remainder.
fn compute_drag_preview(
    carried: &ItemStackData,
    drag: &DragState,
    inventory: &Inventory,
) -> DragPreview {
    let n = drag.slots.len() as i32;
    let place = match drag.button {
        QuickCraftKind::Left => carried.count / n.max(1),
        QuickCraftKind::Right => 1,
    };
    let max = carried.kind.max_stack_size();
    let mut remainder = carried.count;
    let mut slots = HashMap::new();
    for &slot in &drag.slots {
        let existing = match inventory.slot(slot as usize) {
            ItemStack::Present(d) if carried.is_same_item_and_components(d) => d.count,
            _ => 0,
        };
        let new_count = (place + existing).min(max);
        remainder -= new_count - existing;
        slots.insert(slot, stack_with_count(carried, new_count));
    }
    DragPreview { slots, remainder }
}

// Vanilla `PlayerInventory` slot indices.
const SLOT_ARMOR_BASE: u16 = 5;
const SLOT_MAIN_BASE: u16 = 9;
const SLOT_HOTBAR_BASE: u16 = 36;
const SLOT_OFFHAND: u16 = 45;
/// Sentinel for the inventory-tab trash slot (not a real inventory index).
const SLOT_TRASH: u16 = u16::MAX;

fn draw_player_hotbar(
    elements: &mut Vec<MenuElement>,
    ox: f32,
    oy: f32,
    scale: f32,
    inventory: &Inventory,
    tt: &TooltipCtx,
    preview: &HashMap<u16, ItemStack>,
) -> Option<SlotHit> {
    let size = SLOT_SIZE * scale;
    let hotbar = inventory.hotbar_slots();
    let mut clicked_slot = None;
    for col in 0..GRID_COLS {
        let (x, y) = slot_xy(
            ox,
            oy,
            scale,
            GRID_ORIGIN_X + col as f32 * SLOT_STRIDE,
            HOTBAR_Y,
        );
        let slot_num = SLOT_HOTBAR_BASE + col as u16;
        let item = slot_display(preview, slot_num, item_or_empty(hotbar, col));
        clicked_slot = clicked_slot.or(slot_with_tooltip(
            elements,
            x,
            y,
            size,
            scale,
            &item,
            None,
            tt,
            Some(slot_num),
        ));
    }
    clicked_slot
}

/// Overrides a slot's drawn stack with its drag preview, when one is pending.
fn slot_display(preview: &HashMap<u16, ItemStack>, slot_num: u16, actual: ItemStack) -> ItemStack {
    preview.get(&slot_num).cloned().unwrap_or(actual)
}

/// Where the inventory tab puts armour slot `index`, head first: two columns
/// either side of the player, two rows each.
fn inventory_tab_armor_xy(index: usize) -> (f32, f32) {
    (
        INV_ARMOR_X + (index / 2) as f32 * INV_ARMOR_COL_STRIDE,
        INV_ARMOR_Y + (index % 2) as f32 * INV_ARMOR_ROW_STRIDE,
    )
}

/// Where the inventory tab puts main inventory slot `index`, row by row.
fn inventory_tab_main_xy(index: usize) -> (f32, f32) {
    (
        GRID_ORIGIN_X + (index % GRID_COLS) as f32 * SLOT_STRIDE,
        INV_MAIN_Y + (index / GRID_COLS) as f32 * SLOT_STRIDE,
    )
}

fn draw_inventory_layout(
    elements: &mut Vec<MenuElement>,
    ox: f32,
    oy: f32,
    scale: f32,
    inventory: &Inventory,
    tt: &TooltipCtx,
    preview: &HashMap<u16, ItemStack>,
) -> Option<SlotHit> {
    let size = SLOT_SIZE * scale;
    let mut clicked_slot = None;

    let armor = inventory.armor_slots();
    for i in 0..4 {
        let (sx, sy) = inventory_tab_armor_xy(i);
        let (x, y) = slot_xy(ox, oy, scale, sx, sy);
        let slot_num = SLOT_ARMOR_BASE + i as u16;
        let item = slot_display(preview, slot_num, item_or_empty(armor, i));
        clicked_slot = clicked_slot.or(slot_with_tooltip(
            elements,
            x,
            y,
            size,
            scale,
            &item,
            None,
            tt,
            Some(slot_num),
        ));
    }

    let (x, y) = slot_xy(ox, oy, scale, INV_OFFHAND_X, INV_OFFHAND_Y);
    let offhand = slot_display(preview, SLOT_OFFHAND, inventory.offhand().clone());
    clicked_slot = clicked_slot.or(slot_with_tooltip(
        elements,
        x,
        y,
        size,
        scale,
        &offhand,
        None,
        tt,
        Some(SLOT_OFFHAND),
    ));

    let main = inventory.main_slots();
    for row in 0..3usize {
        for col in 0..GRID_COLS {
            let idx = row * GRID_COLS + col;
            let (sx, sy) = inventory_tab_main_xy(idx);
            let (x, y) = slot_xy(ox, oy, scale, sx, sy);
            let slot_num = SLOT_MAIN_BASE + idx as u16;
            let item = slot_display(preview, slot_num, item_or_empty(main, idx));
            clicked_slot = clicked_slot.or(slot_with_tooltip(
                elements,
                x,
                y,
                size,
                scale,
                &item,
                None,
                tt,
                Some(slot_num),
            ));
        }
    }

    clicked_slot = clicked_slot.or(draw_player_hotbar(
        elements, ox, oy, scale, inventory, tt, preview,
    ));

    let (trash_x, trash_y) = slot_xy(ox, oy, scale, INV_TRASH_X, INV_TRASH_Y);
    clicked_slot = clicked_slot.or(slot_with_tooltip(
        elements,
        trash_x,
        trash_y,
        size,
        scale,
        &ItemStack::Empty,
        None,
        tt,
        Some(SLOT_TRASH),
    ));

    clicked_slot
}

fn draw_search_box(
    elements: &mut Vec<MenuElement>,
    field: &crate::ui::text_edit::TextFieldState,
    ox: f32,
    oy: f32,
    scale: f32,
    text_width_fn: &dyn Fn(&str, f32) -> f32,
) {
    let x = ox + SEARCH_BOX_X * scale;
    let y = oy + SEARCH_BOX_Y * scale;
    let h = SEARCH_BOX_H * scale;
    let pad = 1.0 * scale;
    let fs = FONT_SIZE * scale;
    let text_y = y + (h - fs) / 2.0;
    let wf = |t: &str| text_width_fn(t, fs);
    let info = field.render_info(SEARCH_BOX_W * scale, true, &wf);
    let shown = &field.value()[info.display_start..info.display_end];

    crate::ui::common::push_field_text(
        elements,
        &info,
        shown,
        None,
        x + pad,
        text_y,
        fs,
        scale,
        scale,
        WHITE,
        None,
        &wf,
    );
}

/// Returns `true` if the click was consumed by the scrollbar.
fn update_scroll_drag(
    state: &mut CreativeState,
    ox: f32,
    oy: f32,
    scale: f32,
    cursor: (f32, f32),
    clicked: bool,
    mouse_held: bool,
) -> bool {
    let hit_x = ox + SCROLLBAR_X * scale;
    let hit_y = oy + SCROLLBAR_TRACK_Y * scale;
    let hit_w = SCROLLBAR_HIT_W * scale;
    let hit_h = SCROLLBAR_TRACK_H * scale;
    let mut consumed = false;
    if clicked && hit_test(cursor, [hit_x, hit_y, hit_w, hit_h]) {
        state.scroll_dragging = true;
        consumed = true;
    }
    if !mouse_held {
        state.scroll_dragging = false;
    }
    if state.scroll_dragging {
        let track_y = oy + SCROLLBAR_TRACK_Y * scale;
        let half_handle = SCROLLBAR_HANDLE_H * scale / 2.0;
        let usable = (SCROLLBAR_TRACK_H - SCROLLBAR_HANDLE_H - SCROLLBAR_HANDLE_PAD) * scale;
        state.scroll = ((cursor.1 - track_y - half_handle) / usable).clamp(0.0, 1.0);
    }
    consumed
}

fn draw_scrollbar(
    elements: &mut Vec<MenuElement>,
    ox: f32,
    oy: f32,
    scale: f32,
    scroll: f32,
    disabled: bool,
) {
    let track_x = ox + SCROLLBAR_X * scale;
    let track_y = oy + SCROLLBAR_TRACK_Y * scale;
    let track_h = SCROLLBAR_TRACK_H * scale;
    let handle_w = SCROLLBAR_HANDLE_W * scale;
    let handle_h = SCROLLBAR_HANDLE_H * scale;
    let handle_y = track_y + scroll * (track_h - handle_h - SCROLLBAR_HANDLE_PAD * scale);
    let sprite = if disabled {
        SpriteId::CreativeScrollerDisabled
    } else {
        SpriteId::CreativeScroller
    };
    elements.push(MenuElement::Image {
        x: track_x,
        y: handle_y,
        w: handle_w,
        h: handle_h,
        sprite,
        tint: WHITE,
    });
}

fn visible_items(state: &CreativeState) -> Vec<ItemStack> {
    match state.tab.meta().items {
        ItemSource::Static(list) => {
            let extra: &[ItemStack] = if state.tab == CreativeTab::OpBlocks {
                &state.operator_stacks
            } else {
                &[]
            };
            list.iter()
                .map(|&kind| stack_of(kind))
                .chain(extra.iter().cloned())
                .collect()
        }
        ItemSource::Search => {
            let raw = state.search.value().to_lowercase();
            let needle = raw.strip_prefix('#').unwrap_or(&raw);
            let matches = |kind: ItemKind| {
                needle.is_empty() || item_resource_name(kind).to_lowercase().contains(needle)
            };
            search_items_cached(state.operator_tab)
                .iter()
                .map(|&kind| stack_of(kind))
                .chain(state.operator_stacks.iter().cloned())
                .filter(|stack| matches(stack.kind()))
                .collect()
        }
        ItemSource::Empty => Vec::new(),
    }
}

/// `CreativeModeTabs`' operator tab after its plain items: a test block per
/// mode, a light per level from the brightest, and a painting of each variant
/// `#minecraft:placeable` leaves out, smallest first.
pub fn operator_stacks(
    registries: &crate::net::registry_holder::RegistryHolder,
    placeable_paintings: &[i32],
) -> Vec<ItemStack> {
    let with_state = |kind, property: &str, value: String| {
        let mut stack = stack_data(kind);
        stack.component_patch.write(&BlockItemStateProperties {
            properties: vec![(property.to_owned(), value)],
        });
        ItemStack::Present(stack)
    };
    let test_blocks = ["start", "log", "fail", "accept"]
        .into_iter()
        .map(|mode| with_state(ItemKind::TestBlock, "mode", mode.to_owned()));
    let lights = (0..=15)
        .rev()
        .map(|level| with_state(ItemKind::Light, "level", level.to_string()));

    let sizes: Vec<(i32, i32)> = registries
        .get(&crate::net::PAINTING_VARIANT_REGISTRY.into())
        .into_iter()
        .flat_map(|registry| registry.map.values())
        .map(|variant| {
            (
                variant.int("width").unwrap_or(1),
                variant.int("height").unwrap_or(1),
            )
        })
        .collect();
    let paintings = preset_paintings(&sizes, placeable_paintings)
        .into_iter()
        .map(|id| {
            let mut stack = stack_data(ItemKind::Painting);
            // A `Holder` naming a registered variant: its id plus one.
            let mut variant = Vec::new();
            pomme_protocol::wire::write_varint(&mut variant, id + 1);
            stack
                .component_patch
                .set(DataComponentKind::PaintingVariant, variant);
            ItemStack::Present(stack)
        });

    test_blocks.chain(lights).chain(paintings).collect()
}

/// The ids of the painting variants sized `sizes` (width, height) that
/// `placeable` leaves out, in `PAINTING_COMPARATOR`'s order: by area, then by
/// width.
fn preset_paintings(sizes: &[(i32, i32)], placeable: &[i32]) -> Vec<u32> {
    let mut ids: Vec<u32> = (0..sizes.len() as u32)
        .filter(|&id| !placeable.contains(&(id as i32)))
        .collect();
    ids.sort_by_key(|&id| {
        let (width, height) = sizes[id as usize];
        (width * height, width)
    });
    ids
}

fn stack_of(kind: ItemKind) -> ItemStack {
    ItemStack::Present(stack_data(kind))
}

fn stack_data(kind: ItemKind) -> ItemStackData {
    ItemStackData {
        kind,
        count: 1,
        component_patch: Default::default(),
    }
}

/// The search tab's items: every shown tab's, in tab order.
fn search_items_cached(operator_tab: bool) -> &'static [ItemKind] {
    static CACHE: [OnceLock<Vec<ItemKind>>; 2] = [OnceLock::new(), OnceLock::new()];
    CACHE[usize::from(operator_tab)].get_or_init(|| {
        let mut seen = std::collections::HashSet::new();
        let mut out = Vec::new();
        for tab in shown_tabs(operator_tab) {
            if let ItemSource::Static(list) = tab.meta().items {
                for &kind in list {
                    if seen.insert(kind) {
                        out.push(kind);
                    }
                }
            }
        }
        out
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_operator_tab_shows_only_when_allowed_and_joins_the_search() {
        let mut state = CreativeState::new();
        let command_block = OP_BLOCKS_ITEMS[0];
        assert!(!state.tabs().any(|tab| tab == CreativeTab::OpBlocks));
        assert!(!search_items_cached(state.operator_tab).contains(&command_block));

        state.set_operator_tab(Some(Vec::new()));
        assert!(state.tabs().any(|tab| tab == CreativeTab::OpBlocks));
        assert_eq!(
            search_items_cached(state.operator_tab).last(),
            OP_BLOCKS_ITEMS.last()
        );
        assert_eq!(tabs_containing(command_block, true), ["Operator Utilities"]);
        assert!(tabs_containing(command_block, false).is_empty());
    }

    #[test]
    fn the_operator_tab_adds_a_test_block_per_mode_and_a_light_per_level() {
        let stacks = operator_stacks(&Default::default(), &[]);
        let states: Vec<(ItemKind, String, String)> = stacks
            .iter()
            .map(|stack| {
                let ItemStack::Present(data) = stack else {
                    panic!("an empty stack");
                };
                let state = data.component::<BlockItemStateProperties>().unwrap();
                let [(property, value)] = state.properties.try_into().unwrap();
                (data.kind, property, value)
            })
            .collect();
        assert_eq!(states.len(), 20);
        let modes: Vec<&str> = states[..4].iter().map(|s| s.2.as_str()).collect();
        assert_eq!(modes, ["start", "log", "fail", "accept"]);
        assert!(
            states[..4]
                .iter()
                .all(|s| s.0 == ItemKind::TestBlock && s.1 == "mode")
        );
        assert_eq!(states[4], (ItemKind::Light, "level".into(), "15".into()));
        assert_eq!(states[19], (ItemKind::Light, "level".into(), "0".into()));

        let mut state = CreativeState::new();
        state.set_operator_tab(Some(stacks));
        state.select_tab(CreativeTab::OpBlocks);
        assert_eq!(visible_items(&state).len(), OP_BLOCKS_ITEMS.len() + 20);
        state.select_tab(CreativeTab::Search);
        state.search.set_value("light", 100.0, &|_| 0.0);
        let lights = visible_items(&state)
            .iter()
            .filter(|stack| stack.kind() == ItemKind::Light)
            .count();
        assert_eq!(lights, 16);
    }

    #[test]
    fn preset_paintings_skip_the_placeable_and_sort_by_area_then_width() {
        // Ids 0 and 3 are placeable; of the rest, 4 is smallest, then the
        // narrower of the two with area 4, then registry order.
        let sizes = [(1, 1), (4, 1), (2, 2), (1, 2), (1, 1), (2, 2)];
        assert_eq!(preset_paintings(&sizes, &[0, 3]), [4, 2, 5, 1]);
    }

    #[test]
    fn losing_the_operator_tab_while_on_it_selects_the_default_tab() {
        let mut state = CreativeState::new();
        state.set_operator_tab(Some(Vec::new()));
        state.select_tab(CreativeTab::OpBlocks);
        state.scroll = 0.5;

        state.set_operator_tab(Some(Vec::new()));
        assert!(state.tab == CreativeTab::OpBlocks);

        state.set_operator_tab(None);
        assert!(state.tab == CreativeTab::BuildingBlocks);
        assert_eq!(state.scroll, 0.0);
    }

    #[test]
    fn wheel_moves_a_row_per_line_and_clamps() {
        let rows = 4;
        let one_down = subtract_input_from_scroll(0.0, -1.0, rows);
        assert_eq!(first_row(one_down, rows), 1);
        // A fractional (trackpad) input moves part of a row.
        let half = subtract_input_from_scroll(one_down, -0.5, rows);
        assert_eq!(half, 0.375);
        assert_eq!(subtract_input_from_scroll(0.0, 3.0, rows), 0.0);
        assert_eq!(subtract_input_from_scroll(1.0, -10.0, rows), 1.0);
    }

    #[test]
    fn hidden_rows_count_past_the_visible_five() {
        assert_eq!(hidden_rows(45), 0);
        assert_eq!(hidden_rows(46), 1);
        assert_eq!(hidden_rows(90), 5);
    }

    #[test]
    fn survival_inventory_tab_requests_vanilla_player_preview() {
        let mut state = CreativeState::new();
        state.tab = CreativeTab::SurvivalInventory;
        let mut inventory = Inventory::new();
        inventory.set_slot(5, ItemStack::new(ItemKind::DiamondHelmet, 1));

        let preview = player_preview(&state, 390.0, 272.0, (200.0, 100.0), &inventory, 2.0)
            .expect("survival inventory tab must render the player");

        assert_eq!(preview.rect, [146.0, 12.0, 64.0, 86.0]);
        assert_eq!(preview.gui_scale, 2.0);
        assert_eq!(preview.model_scale, 20.0);
        assert_eq!(preview.cursor, (200.0, 100.0));
        assert!(preview.armor[0].is_some());
    }

    #[test]
    fn ordinary_creative_tabs_do_not_request_player_preview() {
        let state = CreativeState::new();
        assert!(
            player_preview(&state, 390.0, 272.0, (200.0, 100.0), &Inventory::new(), 2.0,).is_none()
        );
    }

    /// Inputs one creative frame can carry for the drop tests.
    #[derive(Clone, Copy, Default)]
    struct Frame {
        cursor: (f32, f32),
        clicked: bool,
        right_clicked: bool,
        /// The drop key, with Ctrl held when `Some(true)`.
        drop: Option<bool>,
        throttled: bool,
        shift: bool,
    }

    const SCREEN: (f32, f32) = (390.0, 272.0);
    /// Off the panel, which spans nearly all of `SCREEN`.
    const OUTSIDE: (f32, f32) = (-50.0, -50.0);

    fn run(state: &mut CreativeState, inventory: &Inventory, frame: Frame) -> CreativeAction {
        run_into(&mut Vec::new(), state, inventory, frame)
    }

    /// A press while carrying starts a drag, so its click goes out on the
    /// release frame that follows it.
    fn run_released(
        state: &mut CreativeState,
        inventory: &Inventory,
        frame: Frame,
    ) -> CreativeAction {
        let Frame { cursor, shift, .. } = frame;
        assert!(matches!(run(state, inventory, frame), CreativeAction::None));
        run(
            state,
            inventory,
            Frame {
                cursor,
                shift,
                ..Default::default()
            },
        )
    }

    fn run_into(
        elements: &mut Vec<MenuElement>,
        state: &mut CreativeState,
        inventory: &Inventory,
        frame: Frame,
    ) -> CreativeAction {
        build_creative_inventory(
            elements,
            state,
            SCREEN.0,
            SCREEN.1,
            frame.cursor,
            frame.clicked,
            false,
            frame.right_clicked,
            0.0,
            &[],
            false,
            None,
            false,
            frame.drop,
            !frame.throttled,
            inventory,
            &Default::default(),
            2.0,
            false,
            false,
            false,
            false,
            frame.shift,
            &|_, _| 0.0,
            Vec::new(),
            &mut BundleClick::default(),
        )
    }

    fn centre(target: HoverTarget) -> (f32, f32) {
        slot_center(
            &CreativeState::new(),
            target,
            [0.0; 2],
            SCREEN.0,
            SCREEN.1,
            2.0,
        )
        .unwrap()
    }

    fn dropped_count(action: CreativeAction) -> i32 {
        match action {
            CreativeAction::DropItem(dropped) | CreativeAction::DropSlot { dropped, .. } => {
                dropped.count()
            }
            _ => panic!("expected a drop"),
        }
    }

    fn shift_click(state: &CreativeState, target: HoverTarget) -> Frame {
        Frame {
            cursor: slot_center(state, target, [0.0; 2], SCREEN.0, SCREEN.1, 2.0).unwrap(),
            clicked: true,
            shift: true,
            ..Default::default()
        }
    }

    #[test]
    fn shift_clicking_the_inventory_tab_quick_moves_the_stack() {
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Dirt, 5));
        let mut state = CreativeState::new();
        state.select_tab(CreativeTab::SurvivalInventory);
        let frame = shift_click(&state, HoverTarget::Hotbar(36));
        let CreativeAction::SetSlots(mut slots) = run(&mut state, &inventory, frame) else {
            panic!("expected SetSlots");
        };
        slots.sort_by_key(|(slot, _)| *slot);
        assert_eq!(
            slots,
            [
                (9, ItemStack::new(ItemKind::Dirt, 5)),
                (36, ItemStack::Empty)
            ]
        );
        assert!(state.cursor_item.is_empty());

        state.cursor_item = ItemStack::new(ItemKind::Stone, 3);
        state.last_left_click = None;
        assert!(matches!(
            run_released(&mut state, &inventory, frame),
            CreativeAction::SetSlots(_)
        ));
        assert_eq!(state.cursor_item.count(), 3);
    }

    #[test]
    fn a_shift_double_click_while_carrying_gathers_nothing() {
        let mut inventory = Inventory::new();
        inventory.set_slot(20, ItemStack::new(ItemKind::Stone, 5));
        let mut state = CreativeState::new();
        state.select_tab(CreativeTab::SurvivalInventory);
        state.cursor_item = ItemStack::new(ItemKind::Stone, 3);
        state.last_left_click = Some((36, Instant::now()));
        let frame = shift_click(&state, HoverTarget::Hotbar(36));
        assert!(matches!(
            run(&mut state, &inventory, frame),
            CreativeAction::None
        ));
        assert_eq!(state.cursor_item.count(), 3);
    }

    #[test]
    fn only_a_quick_move_unselects_the_clicked_bundle() {
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Bundle, 1));
        for tab in [CreativeTab::SurvivalInventory, CreativeTab::BuildingBlocks] {
            for (quick, unselected) in [(true, Some(36)), (false, None)] {
                let mut state = CreativeState::new();
                state.select_tab(tab);
                let mut bundle = BundleClick::default();
                click_slot(
                    &mut state,
                    &inventory,
                    36,
                    QuickCraftKind::Left,
                    quick,
                    &mut bundle,
                );
                assert_eq!(bundle.unselected, unselected);
            }
        }
    }

    #[test]
    fn shift_clicking_the_hotbar_on_an_item_tab_empties_the_slot() {
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Dirt, 5));
        let mut state = CreativeState::new();
        let frame = shift_click(&state, HoverTarget::Hotbar(36));
        assert!(matches!(
            run(&mut state, &inventory, frame),
            CreativeAction::SetSlot(36, ItemStack::Empty)
        ));
        assert!(state.cursor_item.is_empty());
        assert!(matches!(
            run(&mut state, &Inventory::new(), frame),
            CreativeAction::None
        ));
    }

    #[test]
    fn shift_clicking_a_catalog_item_carries_a_full_stack() {
        let mut state = CreativeState::new();
        let frame = shift_click(&state, HoverTarget::Catalog(0));
        run(&mut state, &Inventory::new(), frame);
        let ItemStack::Present(carried) = state.cursor_item.clone() else {
            panic!("expected a carried stack");
        };
        let max = carried.kind.max_stack_size();
        assert_eq!(carried.count, max);

        state.cursor_item = stack_with_count(&carried, 1);
        run(&mut state, &Inventory::new(), frame);
        assert_eq!(state.cursor_item.count(), max);

        state.cursor_item = ItemStack::Empty;
        let plain = Frame {
            shift: false,
            ..frame
        };
        run(&mut state, &Inventory::new(), plain);
        assert_eq!(state.cursor_item.count(), 1);
    }

    #[test]
    fn shift_clicking_the_trash_empties_the_inventory_and_keeps_the_cursor() {
        let mut state = CreativeState::new();
        state.select_tab(CreativeTab::SurvivalInventory);
        state.cursor_item = ItemStack::new(ItemKind::Dirt, 3);
        let trash = slot_center(
            &state,
            HoverTarget::Trash,
            [0.0; 2],
            SCREEN.0,
            SCREEN.1,
            2.0,
        )
        .unwrap();
        let click = |shift| Frame {
            cursor: trash,
            clicked: true,
            shift,
            ..Default::default()
        };

        let CreativeAction::SetSlots(slots) = run(&mut state, &Inventory::new(), click(true))
        else {
            panic!("expected SetSlots");
        };
        assert!(
            slots
                .iter()
                .map(|(slot, _)| *slot)
                .eq(0..INVENTORY_MENU_SLOTS)
        );
        assert!(slots.iter().all(|(_, stack)| stack.is_empty()));
        assert_eq!(state.cursor_item.count(), 3);

        run(&mut state, &Inventory::new(), click(false));
        assert!(state.cursor_item.is_empty());
    }

    #[test]
    fn a_carried_bundle_takes_the_clicked_stack_and_a_carried_stack_goes_into_a_bundle() {
        let bundle_of = |stack: &ItemStack| {
            stack
                .as_present()
                .and_then(crate::ui::bundle::contents)
                .map_or(0, |contents| {
                    contents.items.iter().map(ItemStack::count).sum()
                })
        };
        let left_click = |slot| Frame {
            cursor: centre(HoverTarget::Hotbar(slot)),
            clicked: true,
            ..Default::default()
        };
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Dirt, 16));
        inventory.set_slot(37, ItemStack::new(ItemKind::Bundle, 1));

        // Holding the bundle, a click on the dirt puts it in the bundle.
        let mut state = CreativeState::new();
        state.cursor_item = ItemStack::new(ItemKind::Bundle, 1);
        let CreativeAction::SetSlots(slots) = run_released(&mut state, &inventory, left_click(36))
        else {
            panic!("expected the dirt's slot to change");
        };
        assert_eq!(slots, [(36, ItemStack::Empty)]);
        assert_eq!(bundle_of(&state.cursor_item), 16);

        // Holding the dirt, a click on the bundle does the same from the
        // other side.
        let mut state = CreativeState::new();
        state.cursor_item = ItemStack::new(ItemKind::Dirt, 16);
        let CreativeAction::SetSlots(slots) = run_released(&mut state, &inventory, left_click(37))
        else {
            panic!("expected the bundle's slot to change");
        };
        assert!(state.cursor_item.is_empty());
        assert!(matches!(slots.as_slice(), [(37, bundle)] if bundle_of(bundle) == 16));
    }

    #[test]
    fn the_bundle_selection_packet_numbers_slots_as_the_open_tab_does() {
        let mut state = CreativeState::new();
        // An item tab's hotbar follows its 45 catalog slots: slot 36 is 45.
        assert_eq!(state.bundle_packet_offset(), 9);
        state.select_tab(CreativeTab::Search);
        assert_eq!(state.bundle_packet_offset(), 9);
        state.select_tab(CreativeTab::SurvivalInventory);
        assert_eq!(state.bundle_packet_offset(), 0);
    }

    #[test]
    fn only_a_default_stack_names_the_tabs_that_hold_it() {
        let state = CreativeState::new();
        let ItemStack::Present(empty) = ItemStack::new(ItemKind::Bundle, 1) else {
            panic!("a bundle");
        };
        let lines = state.tab_name_lines(&empty);
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].spans[0].text, "Tools & Utilities");

        let mut filled = empty.clone();
        filled
            .component_patch
            .set(DataComponentKind::BundleContents, vec![0]);
        assert!(state.tab_name_lines(&filled).is_empty());
    }

    #[test]
    fn a_real_slot_reports_its_hover_and_leaves_a_bundle_tooltip_to_the_caller() {
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Dirt, 16));
        inventory.set_slot(37, ItemStack::new(ItemKind::Bundle, 1));
        let tooltips = |slot| {
            let mut state = CreativeState::new();
            let mut elements = Vec::new();
            let hover = Frame {
                cursor: centre(HoverTarget::Hotbar(slot)),
                ..Default::default()
            };
            run_into(&mut elements, &mut state, &inventory, hover);
            assert_eq!(state.hovered_slot, Some(slot));
            elements
                .iter()
                .filter(|e| matches!(e, MenuElement::TooltipLines { .. }))
                .count()
        };
        assert_eq!(tooltips(36), 1);
        assert_eq!(tooltips(37), 0);
    }

    #[test]
    fn drop_key_on_a_real_slot_drops_one_or_the_stack() {
        let mut state = CreativeState::new();
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Stone, 5));
        let hotbar = centre(HoverTarget::Hotbar(36));

        for (whole_stack, dropped, left) in [(false, 1, 4), (true, 5, 0)] {
            let action = run(
                &mut state,
                &inventory,
                Frame {
                    cursor: hotbar,
                    drop: Some(whole_stack),
                    ..Default::default()
                },
            );
            let CreativeAction::DropSlot {
                slot,
                dropped: stack,
                remaining,
            } = action
            else {
                panic!("expected DropSlot");
            };
            assert_eq!(
                (slot, stack.count(), remaining.count()),
                (36, dropped, left)
            );
        }
    }

    #[test]
    fn drop_key_on_the_catalog_drops_one_or_a_full_stack() {
        let mut state = CreativeState::new();
        let grid = centre(HoverTarget::Catalog(0));
        for (whole_stack, count) in [(false, 1), (true, 64)] {
            let frame = Frame {
                cursor: grid,
                drop: Some(whole_stack),
                ..Default::default()
            };
            assert_eq!(
                dropped_count(run(&mut state, &Inventory::new(), frame)),
                count
            );
        }
    }

    #[test]
    fn clicking_outside_drops_the_carried_stack() {
        let carrying = |tab| {
            let mut state = CreativeState::new();
            state.select_tab(tab);
            state.cursor_item = ItemStack::new(ItemKind::Stone, 5);
            state
        };
        let left = || Frame {
            cursor: OUTSIDE,
            clicked: true,
            ..Default::default()
        };
        let right = || Frame {
            cursor: OUTSIDE,
            right_clicked: true,
            ..Default::default()
        };

        let mut state = carrying(CreativeTab::BuildingBlocks);
        assert_eq!(dropped_count(run(&mut state, &Inventory::new(), left())), 5);
        assert!(state.cursor_item.is_empty());

        // An item tab splits one off a right click.
        let mut state = carrying(CreativeTab::BuildingBlocks);
        assert_eq!(
            dropped_count(run(&mut state, &Inventory::new(), right())),
            1
        );
        assert_eq!(state.cursor_item.count(), 4);

        // The survival-inventory tab throws it all for either button.
        let mut state = carrying(CreativeTab::SurvivalInventory);
        assert_eq!(
            dropped_count(run(&mut state, &Inventory::new(), right())),
            5
        );
        assert!(state.cursor_item.is_empty());
    }

    #[test]
    fn throttled_drops_change_nothing() {
        let mut state = CreativeState::new();
        let mut inventory = Inventory::new();
        inventory.set_slot(36, ItemStack::new(ItemKind::Stone, 5));
        let action = run(
            &mut state,
            &inventory,
            Frame {
                cursor: centre(HoverTarget::Hotbar(36)),
                drop: Some(false),
                throttled: true,
                ..Default::default()
            },
        );
        assert!(matches!(action, CreativeAction::None));

        state.cursor_item = ItemStack::new(ItemKind::Stone, 5);
        let action = run(
            &mut state,
            &inventory,
            Frame {
                cursor: OUTSIDE,
                clicked: true,
                throttled: true,
                ..Default::default()
            },
        );
        assert!(matches!(action, CreativeAction::None));
        assert_eq!(state.cursor_item.count(), 5, "the carried stack stays");
    }
}
