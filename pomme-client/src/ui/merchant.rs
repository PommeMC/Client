//! The merchant screen (vanilla `MerchantScreen` + `MerchantMenu`): the two
//! payment slots 0 and 1, the result slot 2, player inventory 3..30, hotbar
//! 30..39. The offers, the villager's level and experience arrive in
//! `merchant_offers`; a trade is picked with a `select_trade` packet.

use std::time::Instant;

use pomme_item::ItemStack;

use super::common::{
    FONT_SIZE, SLOT_SIZE, push_button, push_item_count, push_item_glyph, push_item_icon_with_owner,
    push_stack_tooltip, push_tooltip,
};
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, push_backdrop,
    push_cursor_stack,
};
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::trade::{self, Offer};

/// `MerchantScreen`'s `imageWidth` and `imageHeight`.
const PANEL: (f32, f32) = (276.0, 166.0);
/// `MerchantMenu`'s payment and result slots.
const SLOTS: [(f32, f32); 3] = [(136.0, 37.0), (162.0, 37.0), (220.0, 37.0)];
/// `MerchantMenu`'s `addStandardInventorySlots` origin.
const INVENTORY_ORIGIN: (f32, f32) = (108.0, 84.0);
/// `MerchantScreen.NUMBER_OF_OFFER_BUTTONS`.
const BUTTONS: usize = 7;
/// `TRADE_BUTTON_X`, `TRADE_BUTTON_WIDTH` and `TRADE_BUTTON_HEIGHT`; the
/// first button sits at `init`'s `topPos + 16 + 2`.
const BUTTON_X: f32 = 5.0;
const BUTTON_Y: f32 = 18.0;
const BUTTON_SIZE: (f32, f32) = (88.0, 20.0);
/// `SCROLL_BAR_START_X`, `SCROLL_BAR_TOP_POS_Y`, `SCROLLER_WIDTH`,
/// `SCROLLER_HEIGHT` and `SCROLL_BAR_HEIGHT`.
const SCROLL_X: f32 = 94.0;
const SCROLL_Y: f32 = 18.0;
const SCROLLER_SIZE: (f32, f32) = (6.0, 27.0);
const SCROLL_BAR_HEIGHT: i32 = 139;
/// `PROGRESS_BAR_X`, `PROGRESS_BAR_Y` and the bar's size.
const PROGRESS_BAR: [f32; 4] = [136.0, 16.0, 102.0, 5.0];
/// `MerchantScreen.LABEL_Y`.
const LABEL_Y: f32 = 6.0;
/// `inventoryLabelX`, set by the constructor.
const INVENTORY_LABEL_X: f32 = 107.0;
/// `VillagerData.NEXT_LEVEL_XP_THRESHOLDS`.
const NEXT_LEVEL_XP: [i32; 5] = [0, 10, 70, 150, 250];

/// What the screen keeps between frames: the menu's trader state and the
/// screen's own scroll and selection.
#[derive(Default)]
pub struct MerchantState {
    /// `MerchantMenu.getOffers`.
    pub offers: Vec<Offer>,
    /// `MerchantMenu.merchantLevel`.
    level: i32,
    /// `ClientSideMerchant.getVillagerXp`.
    xp: i32,
    show_progress: bool,
    can_restock: bool,
    /// `MerchantScreen.shopItem`.
    shop_item: i32,
    /// `MerchantScreen.scrollOff`.
    scroll_off: i32,
    /// `MerchantScreen.isDragging`.
    dragging: bool,
    /// `MerchantContainer.selectionHint`.
    selection_hint: i32,
    /// `MerchantContainer.futureXp`.
    future_xp: i32,
    /// The trade button last clicked: a widget keeps the focus, and with it
    /// its hover look, until another one is clicked.
    focused_button: Option<usize>,
}

impl MerchantState {
    /// `ClientPacketListener.handleMerchantOffers`.
    pub fn set_offers(
        &mut self,
        offers: Vec<Offer>,
        level: i32,
        xp: i32,
        show_progress: bool,
        can_restock: bool,
    ) {
        self.offers = offers;
        self.level = level;
        self.xp = xp;
        self.show_progress = show_progress;
        self.can_restock = can_restock;
    }

    /// `MerchantContainer.updateSellItem`, run as a payment slot is set: the
    /// result is the selected offer's, or the first the payments satisfy.
    pub fn update_sell_item(&mut self, slots: &mut [ItemStack]) {
        let (a, b) = if slots[0].is_empty() {
            (slots[1].clone(), ItemStack::Empty)
        } else {
            (slots[0].clone(), slots[1].clone())
        };
        if a.is_empty() {
            slots[2] = ItemStack::Empty;
            self.future_xp = 0;
            return;
        }
        if self.offers.is_empty() {
            return;
        }
        let hint = self.selection_hint;
        let mut offer = trade::recipe_for(&self.offers, &a, &b, hint);
        if offer.is_none_or(|offer| self.offers[offer].is_out_of_stock()) {
            offer = trade::recipe_for(&self.offers, &b, &a, hint);
        }
        match offer.map(|offer| &self.offers[offer]) {
            Some(offer) if !offer.is_out_of_stock() => {
                slots[2] = offer.result.clone();
                self.future_xp = offer.xp;
            }
            _ => {
                slots[2] = ItemStack::Empty;
                self.future_xp = 0;
            }
        }
    }

    /// `MerchantScreen.postButtonClick`'s local half: the hint, then the
    /// payments for the trade moved in from the inventory. The caller sends
    /// the packet.
    pub fn select_trade(&mut self, menu: &mut Vec<ItemStack>, index: i32) {
        self.shop_item = index;
        self.selection_hint = index;
        self.update_sell_item(menu);
        crate::player::menu_click::merchant_try_move_items(menu, &self.offers, index);
        self.update_sell_item(menu);
    }

    /// `MerchantScreen.canScroll`.
    fn can_scroll(offers: usize) -> bool {
        offers > BUTTONS
    }

    /// The scroll's last step: `size - 7`.
    fn scroll_steps(&self) -> i32 {
        self.offers.len() as i32 - BUTTONS as i32
    }
}

/// `VillagerData.getMinXpPerLevel`.
fn min_xp(level: i32) -> i32 {
    if can_level_up(level) {
        NEXT_LEVEL_XP[level as usize - 1]
    } else {
        0
    }
}

/// `VillagerData.getMaxXpPerLevel`.
fn max_xp(level: i32) -> i32 {
    if can_level_up(level) {
        NEXT_LEVEL_XP[level as usize]
    } else {
        0
    }
}

/// `VillagerData.canLevelUp`.
fn can_level_up(level: i32) -> bool {
    (1..5).contains(&level)
}

/// The keys `Screen.keyPressed` takes for the trade buttons this frame.
#[derive(Clone, Copy, Default)]
pub struct Keys {
    pub tab: bool,
    /// Shift is held: Tab goes backwards.
    pub shift: bool,
    pub up: bool,
    pub down: bool,
    pub left: bool,
    pub right: bool,
    /// Enter, Space or the keypad's Enter: `AbstractButton.keyPressed`'s
    /// selection keys.
    pub select: bool,
}

/// Where `Screen.keyPressed`'s focus navigation leaves the focus among
/// `visible` buttons. Tab wraps (the screen clears the focus and goes again);
/// an arrow stops at the ends; with nothing focused, Tab and Down take the
/// first button, Shift+Tab and Up the last, and Left and Right the first.
fn navigate(focused: Option<usize>, visible: usize, keys: Keys) -> Option<usize> {
    let last = visible.checked_sub(1)?;
    if keys.tab {
        return Some(match (focused, keys.shift) {
            (None, false) => 0,
            (None, true) => last,
            (Some(at), false) => (at + 1) % visible,
            (Some(at), true) => at.checked_sub(1).unwrap_or(last),
        });
    }
    match focused {
        None if keys.up => Some(last),
        None if keys.down || keys.left || keys.right => Some(0),
        Some(at) if keys.up => Some(at.saturating_sub(1)),
        Some(at) if keys.down => Some((at + 1).min(last)),
        focused => focused,
    }
}

/// The screen's frame: the container interactions, and the trade a button
/// picked.
pub struct MerchantFrame {
    pub container: ContainerResult,
    /// The offer index for a `select_trade` packet.
    pub select_trade: Option<i32>,
    /// A trade button was pressed: its UI click sound.
    pub clicked: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn build_merchant(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    scroll: f32,
    keys: Keys,
    kind: ContainerKind,
    slots: &[ItemStack],
    title: &str,
    state: &mut MerchantState,
    registries: &crate::net::registry_holder::RegistryHolder,
    advanced_tooltips: bool,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
    text_width: &dyn Fn(&str, f32) -> f32,
) -> MerchantFrame {
    let panel = push_backdrop(elements, screen_w, screen_h, gs, PANEL.0, PANEL.1);
    panel.image(
        elements,
        SpriteId::VillagerBackground,
        0.0,
        0.0,
        PANEL.0,
        PANEL.1,
    );
    let size = state.offers.len();
    let scale = panel.scale;
    // The cursor in GUI units, as the mouse events give it.
    let (gx, gy) = ((cursor.0 - panel.ox) / scale, (cursor.1 - panel.oy) / scale);

    // `extractBackground`'s out-of-stock cross over the selected trade.
    if size > 0
        && usize::try_from(state.shop_item)
            .ok()
            .and_then(|index| state.offers.get(index))
            .is_some_and(Offer::is_out_of_stock)
    {
        panel.image(
            elements,
            SpriteId::VillagerOutOfStock,
            182.0,
            35.0,
            28.0,
            21.0,
        );
    }

    // `mouseScrolled`, `mouseDragged`, `mouseClicked` and `mouseReleased`.
    let can_scroll = MerchantState::can_scroll(size);
    if can_scroll {
        let steps = state.scroll_steps();
        if scroll != 0.0 {
            state.scroll_off =
                ((state.scroll_off as f64 - f64::from(scroll)) as i32).clamp(0, steps);
        }
        if state.dragging && input.cursor_moved {
            let span = SCROLL_BAR_HEIGHT as f32 - SCROLLER_SIZE.1;
            let at = (gy - SCROLL_Y - SCROLLER_SIZE.1 / 2.0) / span;
            state.scroll_off = ((at * steps as f32 + 0.5) as i32).clamp(0, steps);
        }
    }
    let pressed = input.left_pressed || input.right_pressed || input.mouse_pressed;
    if pressed
        && can_scroll
        && gx > SCROLL_X
        && gx < SCROLL_X + SCROLLER_SIZE.0
        && gy > SCROLL_Y
        && gy <= SCROLL_Y + SCROLL_BAR_HEIGHT as f32 + 1.0
    {
        state.dragging = true;
    }
    if input.mouse_released {
        state.dragging = false;
    }

    labels(elements, &panel, title, state, text_width);

    // The trade buttons, drawn plain; a press picks the trade.
    let mut select_trade = None;
    state.focused_button = navigate(state.focused_button, BUTTONS.min(size), keys);
    let mut hovered_button = None;
    for index in 0..BUTTONS.min(size) {
        let [x, y, w, h] = panel.rect([
            BUTTON_X,
            BUTTON_Y + index as f32 * BUTTON_SIZE.1,
            BUTTON_SIZE.0,
            BUTTON_SIZE.1,
        ]);
        let hovered = (x..x + w).contains(&cursor.0) && (y..y + h).contains(&cursor.1);
        // A focused button is drawn as the hovered one is: aim the draw at
        // its middle.
        let look = if state.focused_button == Some(index) {
            (x + w / 2.0, y + h / 2.0)
        } else {
            cursor
        };
        push_button(
            elements,
            look,
            x,
            y,
            w,
            h,
            scale,
            FONT_SIZE * scale,
            "",
            true,
        );
        if hovered {
            hovered_button = Some(index);
            if input.left_pressed {
                select_trade = Some(index as i32 + state.scroll_off);
                state.focused_button = Some(index);
            }
        }
        if keys.select && state.focused_button == Some(index) {
            select_trade = Some(index as i32 + state.scroll_off);
        }
    }
    if let Some(index) = select_trade {
        state.shop_item = index;
    }

    let mut slot_ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    slot_ctx.player_rows_at(slots, 3, 30, INVENTORY_ORIGIN.0, INVENTORY_ORIGIN.1);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        slot_ctx.slot(x, y, &slots[num], None, num as u16);
    }
    let (hovered, shown_cursor) = slot_ctx.finish(cursor_item);

    if size > 0 {
        draw_offers(elements, &panel, state);
        if state.show_progress {
            progress_bar(elements, &panel, state);
        }
        // The out-of-stock cross says how to restock when it is hovered.
        if usize::try_from(state.shop_item)
            .ok()
            .and_then(|index| state.offers.get(index))
            .is_some_and(Offer::is_out_of_stock)
            && panel.is_hovering(cursor, [186.0, 35.0, 22.0, 21.0])
            && state.can_restock
        {
            push_tooltip(
                elements,
                cursor,
                screen_w,
                screen_h,
                gs,
                crate::lang::translate("merchant.deprecated")
                    .unwrap_or("Villagers restock up to two times per day."),
            );
        }
        if let Some(button) = hovered_button
            && let Some(offer) = state.offers.get(button + state.scroll_off as usize)
        {
            button_tooltip(
                elements,
                offer,
                gx - BUTTON_X,
                registries,
                advanced_tooltips,
                cursor,
                (screen_w, screen_h),
                gs,
            );
        }
    }

    push_cursor_stack(elements, cursor, scale, &shown_cursor);

    let mut container = if select_trade.is_some() {
        ContainerResult {
            clicked_outside: false,
            ops: Vec::new(),
            button: None,
            hovered,
            pointer: false,
        }
    } else {
        gesture_result(
            input,
            hovered,
            &panel,
            cursor,
            kind,
            slots,
            cursor_item,
            drag,
            last_click,
        )
    };
    container.pointer = hovered_button.is_some();
    MerchantFrame {
        container,
        select_trade,
        clicked: select_trade.is_some(),
    }
}

/// `extractLabels`: the title with the villager's level once it shows
/// progress, the inventory label and the trades label.
fn labels(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    title: &str,
    state: &MerchantState,
    text_width: &dyn Fn(&str, f32) -> f32,
) {
    let shown = if (1..=5).contains(&state.level) && state.show_progress {
        let level =
            crate::lang::translate(&format!("merchant.level.{}", state.level)).unwrap_or_default();
        crate::lang::translate("merchant.title")
            .unwrap_or("%s - %s")
            .replacen("%s", title, 1)
            .replacen("%s", level, 1)
    } else {
        title.to_string()
    };
    let width = text_width(&shown, FONT_SIZE).floor();
    panel.label(
        elements,
        49.0 + (PANEL.0 / 2.0).floor() - (width / 2.0).floor(),
        LABEL_Y,
        &shown,
    );
    let inventory = crate::lang::translate("container.inventory").unwrap_or("Inventory");
    panel.label(elements, INVENTORY_LABEL_X, 72.0, inventory);
    let trades = crate::lang::translate("merchant.trades").unwrap_or("Trades");
    let width = text_width(trades, FONT_SIZE).floor();
    panel.label(
        elements,
        5.0 - (width / 2.0).floor() + 48.0,
        LABEL_Y,
        trades,
    );
}

/// `extractContents`'s offers: the scroller, then each shown offer's costs,
/// arrow and result.
fn draw_offers(elements: &mut Vec<MenuElement>, panel: &Panel, state: &MerchantState) {
    scroller(elements, panel, state);
    let first = if MerchantState::can_scroll(state.offers.len()) {
        state.scroll_off as usize
    } else {
        0
    };
    let shown = state.offers.iter().skip(first).take(BUTTONS);
    for (row, offer) in shown.enumerate() {
        let y = 16.0 + 1.0 + row as f32 * 20.0 + 2.0;
        let (cost_a, base_a) = (offer.cost_a(), offer.base_cost_a());
        cost_a_decorated(elements, panel, &cost_a, &base_a, 10.0, y);
        let cost_b = offer.cost_b();
        if cost_b.is_present() {
            fake_item(elements, panel, &cost_b, 5.0 + 35.0, y);
        }
        let arrow = if offer.is_out_of_stock() {
            SpriteId::VillagerTradeArrowOutOfStock
        } else {
            SpriteId::VillagerTradeArrow
        };
        panel.image(elements, arrow, 5.0 + 35.0 + 20.0, y + 3.0, 10.0, 9.0);
        fake_item(elements, panel, &offer.result, 5.0 + 68.0, y);
    }
}

/// `GuiGraphicsExtractor.fakeItem` and `itemDecorations` at GUI units.
fn fake_item(elements: &mut Vec<MenuElement>, panel: &Panel, stack: &ItemStack, x: f32, y: f32) {
    if let ItemStack::Present(data) = stack {
        let [px, py, ..] = panel.rect([x, y, 0.0, 0.0]);
        push_item_icon_with_owner(
            elements,
            px,
            py,
            SLOT_SIZE * panel.scale,
            panel.scale,
            data,
            None,
        );
    }
}

/// `extractAndDecorateCostA`: the cost as it is now, and when demand or a
/// special price changed its count, the base count struck through before it.
fn cost_a_decorated(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    cost: &ItemStack,
    base: &ItemStack,
    x: f32,
    y: f32,
) {
    let ItemStack::Present(data) = cost else {
        return;
    };
    if base.count() == cost.count() {
        fake_item(elements, panel, cost, x, y);
        return;
    }
    let rect = panel.rect([x, y, SLOT_SIZE, SLOT_SIZE]);
    push_item_glyph(
        elements,
        rect,
        item_resource_name(data.kind),
        Some(data),
        None,
    );
    // Each count is drawn, one included, base first.
    for (count, x) in [(base.count(), x), (cost.count(), x + 14.0)] {
        let [px, py, ..] = panel.rect([x, y, 0.0, 0.0]);
        push_item_count(
            elements,
            px,
            py,
            SLOT_SIZE * panel.scale,
            panel.scale,
            count,
        );
    }
    panel.image(
        elements,
        SpriteId::VillagerDiscountStrikethrough,
        x + 7.0,
        y + 12.0,
        9.0,
        2.0,
    );
}

/// `extractScroller`.
fn scroller(elements: &mut Vec<MenuElement>, panel: &Panel, state: &MerchantState) {
    let steps = state.offers.len() as i32 + 1 - BUTTONS as i32;
    let (sprite, y) = if steps > 1 {
        let overflow = SCROLL_BAR_HEIGHT - (27 + (steps - 1) * SCROLL_BAR_HEIGHT / steps);
        let step = 1 + overflow / steps + SCROLL_BAR_HEIGHT / steps;
        let mut pos = 113.min(state.scroll_off * step);
        if state.scroll_off == steps - 1 {
            pos = 113;
        }
        (SpriteId::VillagerScroller, SCROLL_Y + pos as f32)
    } else {
        (SpriteId::VillagerScrollerDisabled, SCROLL_Y)
    };
    panel.image(
        elements,
        sprite,
        SCROLL_X,
        y,
        SCROLLER_SIZE.0,
        SCROLLER_SIZE.1,
    );
}

/// `extractProgressBar`: the villager's experience towards its next level,
/// and what the selected trade would add.
fn progress_bar(elements: &mut Vec<MenuElement>, panel: &Panel, state: &MerchantState) {
    let level = state.level;
    if level >= 5 {
        return;
    }
    let [x, y, w, h] = PROGRESS_BAR;
    panel.image(elements, SpriteId::VillagerXpBarBackground, x, y, w, h);
    let min = min_xp(level);
    if state.xp < min || !can_level_up(level) {
        return;
    }
    let scale = w / (max_xp(level) - min) as f32;
    let progress = (scale * (state.xp - min) as f32).floor().min(w);
    sub_bar(
        elements,
        panel,
        SpriteId::VillagerXpBarCurrent,
        0.0,
        x,
        y,
        progress,
    );
    if state.future_xp > 0 {
        let more = (state.future_xp as f32 * scale).floor().min(w - progress);
        sub_bar(
            elements,
            panel,
            SpriteId::VillagerXpBarResult,
            progress,
            x + progress,
            y,
            more,
        );
    }
}

/// A slice of a progress bar sprite `width` wide from its `from`, at `x`.
fn sub_bar(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    sprite: SpriteId,
    from: f32,
    x: f32,
    y: f32,
    width: f32,
) {
    let [.., bar_w, bar_h] = PROGRESS_BAR;
    let [px, py, pw, ph] = panel.rect([x, y, width, bar_h]);
    elements.push(MenuElement::SubImage {
        x: px,
        y: py,
        w: pw,
        h: ph,
        sprite,
        src_rect: [from / bar_w, 0.0, (from + width) / bar_w, 1.0],
        tint: [1.0, 1.0, 1.0, 1.0],
    });
}

/// `TradeOfferButton.extractToolTip`: the stack under the cursor along the
/// hovered row, `x` GUI units in from the button.
#[allow(clippy::too_many_arguments)]
fn button_tooltip(
    elements: &mut Vec<MenuElement>,
    offer: &Offer,
    x: f32,
    registries: &crate::net::registry_holder::RegistryHolder,
    advanced: bool,
    cursor: (f32, f32),
    screen: (f32, f32),
    gs: f32,
) {
    let stack = if x < 20.0 {
        offer.cost_a()
    } else if x < 50.0 && x > 30.0 {
        offer.cost_b()
    } else if x > 65.0 {
        offer.result.clone()
    } else {
        return;
    };
    if let ItemStack::Present(data) = &stack {
        push_stack_tooltip(
            elements, data, registries, advanced, cursor, screen.0, screen.1, gs,
        );
    }
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;
    use crate::trade::offer;

    fn menu() -> Vec<ItemStack> {
        vec![ItemStack::Empty; 39]
    }

    fn state(offers: Vec<Offer>) -> MerchantState {
        let mut state = MerchantState::default();
        state.set_offers(offers, 1, 0, true, true);
        state
    }

    #[test]
    fn the_result_follows_the_payments_and_clears_without_them() {
        let mut state = state(vec![offer((ItemKind::Emerald, 2), (ItemKind::Bread, 3))]);
        let mut menu = menu();
        menu[0] = ItemStack::new(ItemKind::Emerald, 2);
        state.update_sell_item(&mut menu);
        assert_eq!(menu[2], ItemStack::new(ItemKind::Bread, 3));
        assert_eq!(state.future_xp, 2);
        menu[0] = ItemStack::Empty;
        state.update_sell_item(&mut menu);
        assert!(menu[2].is_empty());
        assert_eq!(state.future_xp, 0);
    }

    #[test]
    fn a_payment_in_the_second_slot_alone_is_tried_as_the_first() {
        let mut state = state(vec![offer((ItemKind::Emerald, 1), (ItemKind::Apple, 1))]);
        let mut menu = menu();
        menu[1] = ItemStack::new(ItemKind::Emerald, 1);
        state.update_sell_item(&mut menu);
        assert_eq!(menu[2], ItemStack::new(ItemKind::Apple, 1));
    }

    #[test]
    fn an_out_of_stock_offer_gives_no_result() {
        let mut spent = offer((ItemKind::Emerald, 1), (ItemKind::Apple, 1));
        spent.uses = spent.max_uses;
        let mut state = state(vec![spent]);
        let mut menu = menu();
        menu[0] = ItemStack::new(ItemKind::Emerald, 1);
        menu[2] = ItemStack::new(ItemKind::Apple, 1);
        state.update_sell_item(&mut menu);
        assert!(menu[2].is_empty());
    }

    #[test]
    fn without_offers_a_payment_leaves_the_result_alone() {
        let mut state = state(Vec::new());
        let mut menu = menu();
        menu[0] = ItemStack::new(ItemKind::Emerald, 1);
        menu[2] = ItemStack::new(ItemKind::Apple, 1);
        state.update_sell_item(&mut menu);
        assert_eq!(menu[2], ItemStack::new(ItemKind::Apple, 1));
    }

    #[test]
    fn the_level_bar_runs_between_the_thresholds() {
        assert_eq!((min_xp(1), max_xp(1)), (0, 10));
        assert_eq!((min_xp(4), max_xp(4)), (150, 250));
        assert!(!can_level_up(5));
        assert_eq!((min_xp(5), max_xp(5)), (0, 0));
    }

    fn keys(f: impl FnOnce(&mut Keys)) -> Keys {
        let mut keys = Keys::default();
        f(&mut keys);
        keys
    }

    #[test]
    fn tab_cycles_the_buttons_and_wraps_both_ways() {
        let tab = keys(|k| k.tab = true);
        let back = keys(|k| (k.tab, k.shift) = (true, true));
        assert_eq!(navigate(None, 7, tab), Some(0));
        assert_eq!(navigate(Some(3), 7, tab), Some(4));
        assert_eq!(navigate(Some(6), 7, tab), Some(0));
        assert_eq!(navigate(None, 7, back), Some(6));
        assert_eq!(navigate(Some(0), 7, back), Some(6));
        assert_eq!(navigate(Some(5), 7, back), Some(4));
        // Only the buttons that show count.
        assert_eq!(navigate(Some(2), 3, tab), Some(0));
    }

    #[test]
    fn arrows_stop_at_the_ends_and_start_from_the_nearer_end() {
        let up = keys(|k| k.up = true);
        let down = keys(|k| k.down = true);
        let side = keys(|k| k.left = true);
        assert_eq!(navigate(None, 7, down), Some(0));
        assert_eq!(navigate(None, 7, up), Some(6));
        assert_eq!(navigate(None, 7, side), Some(0));
        assert_eq!(navigate(Some(6), 7, down), Some(6));
        assert_eq!(navigate(Some(0), 7, up), Some(0));
        assert_eq!(navigate(Some(2), 7, down), Some(3));
        assert_eq!(navigate(Some(2), 7, up), Some(1));
        // Left and Right move nothing once a button has the focus.
        assert_eq!(navigate(Some(4), 7, side), Some(4));
    }

    #[test]
    fn nothing_to_focus_without_offers() {
        assert_eq!(navigate(None, 0, keys(|k| k.tab = true)), None);
    }

    #[test]
    fn only_more_than_seven_offers_scroll() {
        assert!(!MerchantState::can_scroll(7));
        assert!(MerchantState::can_scroll(8));
    }
}
