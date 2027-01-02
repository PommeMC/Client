//! Shared pieces for container screens (survival inventory, crafting table,
//! furnace): the click/drag gesture state machine and per-frame slot drawing.

use std::collections::HashMap;
use std::time::Instant;

use pomme_item::ItemStack;

use super::common::{
    FONT_SIZE, SLOT_LABEL_COLOR, SLOT_SIZE, SLOT_STRIDE, WHITE, gui_centered, hit_test,
    push_gradient_overlay, push_item_icon,
};
use crate::player::click::{
    ClickOperation, CloneClick, PickupAllClick, PickupClick, QuickCraftClick, QuickCraftKind,
    QuickCraftStatus, QuickMoveClick, SwapClick, ThrowClick,
};
use crate::player::menu_click::{self, ContainerKind};
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::block::item_model::ItemHolder;

const DOUBLE_CLICK_MS: u128 = 250;

/// Active click-drag: which button, and the slots covered so far.
pub type DragState = (QuickCraftKind, Vec<u16>);

/// What a container screen's frame produced.
pub struct ContainerResult {
    pub clicked_outside: bool,
    /// Container-click operations to send this frame (usually 0-1; a drag
    /// release emits a start/add.../end sequence).
    pub ops: Vec<ClickOperation>,
    /// Menu button clicked this frame (`ServerboundContainerButtonClick`),
    /// e.g. an enchantment option.
    pub button: Option<u32>,
    /// Slot under the cursor this frame, for bundle mouse actions/tooltips.
    pub hovered: Option<u16>,
    /// The screen asks for the hand cursor this frame (vanilla
    /// `requestCursor(CursorTypes.POINTING_HAND)`).
    pub pointer: bool,
}

impl ContainerResult {
    /// For a press a menu button took, which clicks no slot.
    pub fn consumed(hovered: Option<u16>) -> Self {
        Self {
            clicked_outside: false,
            ops: Vec::new(),
            button: None,
            hovered,
            pointer: false,
        }
    }
}

/// Input for a container screen this frame.
pub struct ContainerInput {
    pub left_pressed: bool,
    pub right_pressed: bool,
    pub middle_pressed: bool,
    /// Any mouse button pressed this frame.
    pub mouse_pressed: bool,
    /// Any mouse button released this frame.
    pub mouse_released: bool,
    pub left_held: bool,
    pub right_held: bool,
    /// The cursor moved this frame, which is when vanilla `mouseDragged`
    /// runs.
    pub cursor_moved: bool,
    pub shift: bool,
    /// Hotbar digit pressed this frame (vanilla `keyHotbarSlots` swap).
    pub hotbar_swap: Option<u8>,
    /// F pressed: swap the hovered slot with the offhand.
    pub swap_offhand: bool,
    /// Q pressed: throw from the hovered slot.
    pub throw: bool,
    /// Ctrl held with Q: throw the whole stack.
    pub throw_all: bool,
}

/// The keys `Screen.keyPressed` takes for a screen's buttons this frame.
#[derive(Clone, Copy, Default)]
pub struct WidgetKeys {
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

impl ContainerInput {
    fn any_pressed(&self) -> bool {
        self.left_pressed || self.right_pressed || self.mouse_pressed
    }
}

/// The scrolled grid of menu buttons the stonecutter and the loom list their
/// choices in, in GUI units.
pub struct ScrollGrid {
    pub origin: (f32, f32),
    pub cell: (f32, f32),
    pub rows: usize,
    /// The top of the scroller at rest.
    pub scroller_y: f32,
    pub track_height: f32,
}

impl ScrollGrid {
    const COLUMNS: usize = 4;
    const SCROLLER_X: f32 = 119.0;
    const SCROLLER_SIZE: (f32, f32) = (12.0, 15.0);
    /// Where `mouseClicked` takes hold of the scroller, above its track.
    const GRAB_Y: f32 = 9.0;

    pub fn shown(&self) -> usize {
        Self::COLUMNS * self.rows
    }

    pub fn offscreen_rows(&self, count: usize) -> usize {
        count.div_ceil(Self::COLUMNS).saturating_sub(self.rows)
    }

    /// The `[x, y, w, h]` of the cell `pos` places from the first shown.
    pub fn cell(&self, pos: usize) -> [f32; 4] {
        let (w, h) = self.cell;
        [
            self.origin.0 + (pos % Self::COLUMNS) as f32 * w,
            self.origin.1 + (pos / Self::COLUMNS) as f32 * h,
            w,
            h,
        ]
    }

    /// The scroller's track from `y` down.
    fn track(&self, y: f32) -> [f32; 4] {
        [
            Self::SCROLLER_X,
            y,
            Self::SCROLLER_SIZE.0,
            self.track_height,
        ]
    }

    pub fn track_holds(&self, panel: &Panel, cursor: (f32, f32)) -> bool {
        panel.holds(cursor, self.track(self.scroller_y))
    }
}

#[derive(Default)]
pub struct GridScroll {
    /// `scrollOffs`, 0 to 1.
    offs: f32,
    start_row: usize,
    held: bool,
}

impl GridScroll {
    pub fn reset(&mut self) {
        self.offs = 0.0;
        self.start_row = 0;
    }

    pub fn first(&self) -> usize {
        self.start_row * ScrollGrid::COLUMNS
    }

    pub fn scroll_to(&mut self, grid: &ScrollGrid, offs: f32, count: usize) {
        self.offs = offs.clamp(0.0, 1.0);
        self.start_row = (self.offs * grid.offscreen_rows(count) as f32 + 0.5) as usize;
    }

    /// The mouse over a grid of `count` cells: a wheel or drag scrolls it, and
    /// a press picks the cell `pick` takes, returned as its button, or else
    /// holds the scroller.
    #[allow(clippy::too_many_arguments)]
    pub fn update(
        &mut self,
        grid: &ScrollGrid,
        panel: &Panel,
        cursor: (f32, f32),
        input: &ContainerInput,
        wheel: f32,
        count: usize,
        pick: impl FnMut(usize) -> bool,
    ) -> Option<u32> {
        if grid.offscreen_rows(count) > 0 {
            self.drag_and_wheel(grid, panel, cursor, input, wheel, count);
        }
        let pressed = count > 0 && input.any_pressed();
        let button = pressed
            .then(|| self.picked(grid, panel, cursor, pick))
            .flatten();
        if pressed && button.is_none() && panel.holds(cursor, grid.track(ScrollGrid::GRAB_Y)) {
            self.held = true;
        }
        // After the press, so a click within a frame ends too.
        if input.mouse_released {
            self.held = false;
        }
        button
    }

    /// `mouseDragged` and `mouseScrolled`.
    fn drag_and_wheel(
        &mut self,
        grid: &ScrollGrid,
        panel: &Panel,
        cursor: (f32, f32),
        input: &ContainerInput,
        wheel: f32,
        count: usize,
    ) {
        if self.held && input.cursor_moved {
            let top = panel.oy + grid.origin.1 * panel.scale;
            let height = grid.track_height * panel.scale;
            let grip = ScrollGrid::SCROLLER_SIZE.1 * panel.scale;
            let offs = (cursor.1 - top - grip / 2.0) / (height - grip);
            self.scroll_to(grid, offs, count);
        }
        if wheel != 0.0 {
            let rows = grid.offscreen_rows(count) as f32;
            self.scroll_to(grid, self.offs - wheel / rows, count);
        }
    }

    /// `mouseClicked`, for any mouse button: the cell under the cursor that
    /// `pick` takes, by its index.
    fn picked(
        &self,
        grid: &ScrollGrid,
        panel: &Panel,
        cursor: (f32, f32),
        mut pick: impl FnMut(usize) -> bool,
    ) -> Option<u32> {
        (0..grid.shown())
            .find(|&pos| panel.holds(cursor, grid.cell(pos)) && pick(self.first() + pos))
            .map(|pos| (self.first() + pos) as u32)
    }

    pub fn push_scroller(
        &self,
        elements: &mut Vec<MenuElement>,
        grid: &ScrollGrid,
        panel: &Panel,
        count: usize,
        [active, disabled]: [SpriteId; 2],
    ) {
        let sprite = if grid.offscreen_rows(count) > 0 {
            active
        } else {
            disabled
        };
        let (w, h) = ScrollGrid::SCROLLER_SIZE;
        let y = grid.scroller_y + (41.0 * self.offs).trunc();
        panel.image(elements, sprite, ScrollGrid::SCROLLER_X, y, w, h);
    }
}

/// The centered container panel's placement on screen.
pub struct Panel {
    pub scale: f32,
    pub ox: f32,
    pub oy: f32,
    pub w: f32,
    pub h: f32,
}

impl Panel {
    pub fn contains(&self, cursor: (f32, f32)) -> bool {
        hit_test(cursor, [self.ox, self.oy, self.w, self.h])
    }

    /// A GUI-unit `[x, y, w, h]` in screen pixels.
    pub fn rect(&self, [x, y, w, h]: [f32; 4]) -> [f32; 4] {
        let s = self.scale;
        [self.ox + x * s, self.oy + y * s, w * s, h * s]
    }

    /// Whether the GUI-unit `rect` holds `cursor`.
    pub fn holds(&self, cursor: (f32, f32), rect: [f32; 4]) -> bool {
        hit_test(cursor, self.rect(rect))
    }

    /// The player inventory's label (vanilla `playerInventoryTitle`) at
    /// GUI-unit height `y`.
    pub fn inventory_label(&self, elements: &mut Vec<MenuElement>, y: f32) {
        self.inventory_label_at(elements, 8.0, y);
    }

    /// The same at a screen's own `inventoryLabelX`.
    pub fn inventory_label_at(&self, elements: &mut Vec<MenuElement>, x: f32, y: f32) {
        let title = crate::lang::translate("container.inventory").unwrap_or("Inventory");
        self.label(elements, x, y, title);
    }

    /// A dark, unshadowed menu label at GUI-unit position.
    pub fn label(&self, elements: &mut Vec<MenuElement>, x: f32, y: f32, text: &str) {
        let [x, y, _, _] = self.rect([x, y, 0.0, 0.0]);
        elements.push(MenuElement::TextFlat {
            x,
            y,
            text: text.into(),
            scale: FONT_SIZE * self.scale,
            color: SLOT_LABEL_COLOR,
        });
    }

    /// An untinted sprite at a GUI-unit rectangle.
    pub fn image(
        &self,
        elements: &mut Vec<MenuElement>,
        sprite: SpriteId,
        x: f32,
        y: f32,
        w: f32,
        h: f32,
    ) {
        self.faded_image(elements, sprite, [x, y, w, h], 1.0);
    }

    /// A sprite at a GUI-unit `[x, y, w, h]`, drawn at `alpha`.
    pub fn faded_image(
        &self,
        elements: &mut Vec<MenuElement>,
        sprite: SpriteId,
        rect: [f32; 4],
        alpha: f32,
    ) {
        let [x, y, w, h] = self.rect(rect);
        elements.push(MenuElement::Image {
            x,
            y,
            w,
            h,
            sprite,
            tint: [1.0, 1.0, 1.0, alpha],
        });
    }

    /// Vanilla `AbstractContainerScreen.isHovering`: the GUI-unit rectangle
    /// grown a unit on each side holds `cursor`.
    pub fn is_hovering(&self, cursor: (f32, f32), [x, y, w, h]: [f32; 4]) -> bool {
        let gx = (cursor.0 - self.ox) / self.scale;
        let gy = (cursor.1 - self.oy) / self.scale;
        gx >= x - 1.0 && gx < x + w + 1.0 && gy >= y - 1.0 && gy < y + h + 1.0
    }
}

/// The GUI scale a `panel_w`×`panel_h` panel draws at: `gs`, shrunk to fit.
pub fn panel_scale(screen_w: f32, screen_h: f32, gs: f32, panel_w: f32, panel_h: f32) -> f32 {
    gs.min(screen_w / panel_w).min(screen_h / panel_h)
}

/// Vanilla `Screen.extractTransparentBackground`, the dimming behind in-game
/// screens.
pub fn push_transparent_background(elements: &mut Vec<MenuElement>, screen_w: f32, screen_h: f32) {
    push_gradient_overlay(
        elements,
        screen_w,
        screen_h,
        crate::ui::text::argb32(0xC010_1010),
        crate::ui::text::argb32(0xD010_1010),
    );
}

/// The dimmed backdrop and the centered panel placement for a `panel_w` x
/// `panel_h` (GUI units) container, without a background sprite.
pub fn push_backdrop(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_w: f32,
    panel_h: f32,
) -> Panel {
    push_transparent_background(elements, screen_w, screen_h);
    panel_at(screen_w, screen_h, gs, panel_w, panel_h, 0.0)
}

/// The placement of a `panel_w` x `panel_h` (GUI units) panel, centered and
/// then shifted `x_offset` GUI units right.
pub fn panel_at(
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_w: f32,
    panel_h: f32,
    x_offset: f32,
) -> Panel {
    let scale = panel_scale(screen_w, screen_h, gs, panel_w, panel_h);
    let w = panel_w * scale;
    let h = panel_h * scale;
    Panel {
        scale,
        ox: gui_centered(screen_w, panel_w, scale) + x_offset * scale,
        oy: gui_centered(screen_h, panel_h, scale),
        w,
        h,
    }
}

/// A centred title's x on the 176-wide panel: vanilla
/// `(imageWidth - font.width(title)) / 2`.
pub fn centred_title_x(title: &str, text_width_fn: &dyn Fn(&str, f32) -> f32) -> f32 {
    ((176.0 - text_width_fn(title, FONT_SIZE)) / 2.0).floor()
}

/// The dimmed backdrop and the centered 176 x `panel_h` container background
/// sprite.
pub fn push_panel(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_h: f32,
    sprite: SpriteId,
) -> Panel {
    push_panel_offset(elements, screen_w, screen_h, gs, panel_h, sprite, 0.0)
}

/// Container panel with a horizontal GUI-unit offset from the normal centered
/// position. Vanilla recipe-book screens shift the main 176-wide panel by 77
/// GUI units when the book is open on a wide screen.
pub fn push_panel_offset(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    panel_h: f32,
    sprite: SpriteId,
    x_offset: f32,
) -> Panel {
    push_transparent_background(elements, screen_w, screen_h);
    let panel = panel_at(screen_w, screen_h, gs, 176.0, panel_h, x_offset);
    panel.image(elements, sprite, 0.0, 0.0, 176.0, panel_h);
    panel
}

/// A sprite scissored to a sub-rectangle, both `[x, y, w, h]` in GUI units.
pub fn push_clipped_sprite(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    sprite: SpriteId,
    rect: [f32; 4],
    clip: [f32; 4],
) {
    let s = panel.scale;
    elements.push(MenuElement::ScissorPush {
        x: panel.ox + clip[0] * s,
        y: panel.oy + clip[1] * s,
        w: clip[2] * s,
        h: clip[3] * s,
    });
    panel.image(elements, sprite, rect[0], rect[1], rect[2], rect[3]);
    elements.push(MenuElement::ScissorPop);
}

/// Per-frame slot drawing context: positions slots in GUI units, substitutes
/// the live drag preview, and accumulates the hovered slot.
pub struct SlotCtx<'e> {
    elements: &'e mut Vec<MenuElement>,
    scale: f32,
    ox: f32,
    oy: f32,
    cursor: (f32, f32),
    /// What each drag-covered slot would receive and the remainder left on the
    /// cursor. Read-only; the real change happens on release.
    preview: Option<(HashMap<u16, ItemStack>, ItemStack)>,
    /// A one-slot drag's slot, which vanilla `extractSlot` leaves undrawn.
    hidden: Option<u16>,
    hovered: Option<u16>,
}

impl<'e> SlotCtx<'e> {
    pub fn new(
        elements: &'e mut Vec<MenuElement>,
        panel: &Panel,
        cursor: (f32, f32),
        kind: ContainerKind,
        slots: &[ItemStack],
        cursor_item: &ItemStack,
        drag: &Option<DragState>,
    ) -> Self {
        // Vanilla previews a drag only once it covers two slots.
        let (preview, hidden) = match drag {
            Some((_, covered)) if covered.len() == 1 => (None, Some(covered[0])),
            Some((drag_kind, covered)) if covered.len() > 1 => {
                let (changed, remainder) =
                    menu_click::drag_distribution(kind, slots, cursor_item, drag_kind, covered);
                (Some((changed.into_iter().collect(), remainder)), None)
            }
            _ => (None, None),
        };
        Self {
            elements,
            scale: panel.scale,
            ox: panel.ox,
            oy: panel.oy,
            cursor,
            preview,
            hidden,
            hovered: None,
        }
    }

    /// Draws a slot at GUI-unit position (x, y), recording it as hovered when
    /// the cursor is over it.
    pub fn slot(&mut self, x: f32, y: f32, item: &ItemStack, empty: Option<SpriteId>, num: u16) {
        self.slot_with_owner(x, y, item, empty, num, Some(ItemHolder::RIGHT_HANDED));
    }

    /// Vanilla's `fakeItem` path: the icon has no LivingEntity owner, so
    /// `minecraft:team` tint sources use their configured default.
    pub fn fake_slot(
        &mut self,
        x: f32,
        y: f32,
        item: &ItemStack,
        empty: Option<SpriteId>,
        num: u16,
    ) {
        self.slot_with_owner(x, y, item, empty, num, None);
    }

    fn slot_with_owner(
        &mut self,
        x: f32,
        y: f32,
        item: &ItemStack,
        empty: Option<SpriteId>,
        num: u16,
        owner: Option<ItemHolder>,
    ) {
        let (px, py, hovered) = self.place(x, y, num);
        let (shown, empty) = if self.hidden == Some(num) {
            (&ItemStack::Empty, None)
        } else {
            let shown = self
                .preview
                .as_ref()
                .and_then(|(m, _)| m.get(&num))
                .unwrap_or(item);
            (shown, empty)
        };
        super::common::push_slot_contents(
            self.elements,
            px,
            py,
            SLOT_SIZE * self.scale,
            self.scale,
            hovered,
            shown,
            empty,
            owner,
        );
    }

    /// A slot drawn as an 18x18 `sprite` over its frame instead of its item
    /// (vanilla `CrafterScreen.extractDisabledSlot`), highlighted as usual.
    pub fn sprite_slot(&mut self, x: f32, y: f32, sprite: SpriteId, num: u16) {
        let (px, py, hovered) = self.place(x, y, num);
        let s = self.scale;
        super::common::push_highlighted(self.elements, px, py, s, hovered, |elements| {
            elements.push(MenuElement::Image {
                x: px - s,
                y: py - s,
                w: 18.0 * s,
                h: 18.0 * s,
                sprite,
                tint: WHITE,
            });
        });
    }

    /// A fake-item slot vanilla never highlights (`isHighlightable` false,
    /// the crafter's `NonInteractiveResultSlot`); hovering still counts.
    pub fn unhighlighted_fake_slot(&mut self, x: f32, y: f32, item: &ItemStack, num: u16) {
        let (px, py, _) = self.place(x, y, num);
        if let ItemStack::Present(data) = item {
            super::common::push_item_icon_with_owner(
                self.elements,
                px,
                py,
                SLOT_SIZE * self.scale,
                self.scale,
                data,
                None,
            );
        }
    }

    /// A slot's screen position from GUI units, recording it as hovered when
    /// the cursor is over it.
    fn place(&mut self, x: f32, y: f32, num: u16) -> (f32, f32, bool) {
        let px = self.ox + x * self.scale;
        let py = self.oy + y * self.scale;
        let hovered =
            super::common::slot_hovered(self.cursor, px, py, SLOT_SIZE * self.scale, self.scale);
        if hovered {
            self.hovered = self.hovered.or(Some(num));
        }
        (px, py, hovered)
    }

    /// The three main-inventory rows starting at GUI-unit `main_y` and the
    /// hotbar 58 below, reading container slots starting at the given bases.
    pub fn player_rows(
        &mut self,
        slots: &[ItemStack],
        main_base: u16,
        hotbar_base: u16,
        main_y: f32,
    ) {
        self.player_rows_at(slots, main_base, hotbar_base, 8.0, main_y);
    }

    /// [`Self::player_rows`] with its left edge at GUI-unit `x`.
    pub fn player_rows_at(
        &mut self,
        slots: &[ItemStack],
        main_base: u16,
        hotbar_base: u16,
        x: f32,
        main_y: f32,
    ) {
        for row in 0..3u16 {
            for col in 0..9u16 {
                let num = main_base + row * 9 + col;
                let item = slots.get(num as usize).unwrap_or(&ItemStack::Empty);
                self.slot(
                    x + col as f32 * SLOT_STRIDE,
                    main_y + row as f32 * SLOT_STRIDE,
                    item,
                    None,
                    num,
                );
            }
        }
        for col in 0..9u16 {
            let num = hotbar_base + col;
            let item = slots.get(num as usize).unwrap_or(&ItemStack::Empty);
            self.slot(x + col as f32 * SLOT_STRIDE, main_y + 58.0, item, None, num);
        }
    }

    /// Ends slot drawing: the hovered slot, and the stack that should ride the
    /// cursor (the un-distributed drag remainder while dragging).
    pub fn finish(self, cursor_item: &ItemStack) -> (Option<u16>, ItemStack) {
        let shown = self
            .preview
            .map(|(_, r)| r)
            .unwrap_or_else(|| cursor_item.clone());
        (self.hovered, shown)
    }
}

/// The carried stack rides the cursor, on top of everything.
pub fn push_cursor_stack(
    elements: &mut Vec<MenuElement>,
    cursor: (f32, f32),
    scale: f32,
    item: &ItemStack,
) {
    if let ItemStack::Present(data) = item {
        let size = SLOT_SIZE * scale;
        push_item_icon(
            elements,
            cursor.0 - size / 2.0,
            cursor.1 - size / 2.0,
            size,
            scale,
            data,
        );
    }
}

/// Keyboard shortcuts on the hovered slot, vanilla
/// `AbstractContainerScreen.keyPressed`: with an empty cursor, F / 1-9 swap it
/// with the offhand / a hotbar slot; over an item, middle-click CLONEs and
/// Q THROWs (Ctrl = whole stack).
fn resolve_key_ops(
    input: &ContainerInput,
    hovered: Option<u16>,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
) -> Vec<ClickOperation> {
    let mut ops = Vec::new();
    let Some(slot) = hovered else {
        return ops;
    };
    if cursor_item.is_empty() {
        if input.swap_offhand {
            ops.push(ClickOperation::Swap(SwapClick {
                source_slot: slot,
                target_slot: 40,
            }));
        } else if let Some(i) = input.hotbar_swap {
            ops.push(ClickOperation::Swap(SwapClick {
                source_slot: slot,
                target_slot: i,
            }));
        }
    }
    if slots.get(slot as usize).is_some_and(ItemStack::is_present) {
        if input.middle_pressed {
            ops.push(ClickOperation::Clone(CloneClick { slot }));
        } else if input.throw {
            ops.push(ClickOperation::Throw(if input.throw_all {
                ThrowClick::All { slot }
            } else {
                ThrowClick::Single { slot }
            }));
        }
    }
    ops
}

/// The frame's gesture as a [`ContainerResult`], for screens without menu
/// buttons.
#[allow(clippy::too_many_arguments)]
pub fn gesture_result(
    input: &ContainerInput,
    hovered: Option<u16>,
    panel: &Panel,
    cursor: (f32, f32),
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
) -> ContainerResult {
    let (ops, clicked_outside) = resolve_gesture(
        input,
        hovered,
        panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    );
    ContainerResult {
        clicked_outside,
        ops,
        button: None,
        hovered,
        pointer: false,
    }
}

/// Turns this frame's input + hover into container-click operations, driving
/// the drag state machine. The server applies and resyncs, so no local
/// prediction. Returns the ops and whether an empty-handed click landed
/// outside the panel (a close request).
#[allow(clippy::too_many_arguments)]
pub fn resolve_gesture(
    input: &ContainerInput,
    hovered: Option<u16>,
    panel: &Panel,
    cursor: (f32, f32),
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
) -> (Vec<ClickOperation>, bool) {
    let carrying = cursor_item.is_present();
    let outside = !panel.contains(cursor);
    let mut ops = resolve_key_ops(input, hovered, slots, cursor_item);

    if let Some(active) = drag {
        if extend_drag(active, input, hovered, kind, slots, cursor_item) {
            return (ops, false);
        }
        let (drag_kind, covered) = active;
        // Released: any covered slot sends the drag (vanilla
        // `quickCraftToSlots`; the server makes a one-slot drag a click), none
        // falls back to a click wherever the cursor is now (vanilla
        // `mouseReleased`, -999 outside).
        let drag_kind = *drag_kind;
        let covered = std::mem::take(covered);
        *drag = None;
        if !covered.is_empty() {
            ops.push(quick_craft(&drag_kind, QuickCraftStatus::Start));
            for s in covered {
                ops.push(quick_craft(&drag_kind, QuickCraftStatus::Add { slot: s }));
            }
            ops.push(quick_craft(&drag_kind, QuickCraftStatus::End));
        } else if carrying {
            // Vanilla only falls back to a click while still carrying.
            if let Some(s) = hovered {
                ops.push(slot_click(&drag_kind, s, input.shift));
            } else if outside {
                ops.push(pickup(&drag_kind, None));
            }
        }
        return (ops, false);
    }

    if !(input.left_pressed || input.right_pressed) {
        return (ops, false);
    }
    let click_kind = if input.left_pressed {
        QuickCraftKind::Left
    } else {
        QuickCraftKind::Right
    };

    if outside {
        // Outside click: drop the cursor stack, else request a close.
        // TODO: vanilla keeps the screen open and sends a THROW click at
        // slot -999 even with an empty cursor (`AbstractContainerScreen.
        // mouseClicked`); changing it needs a Peel capture.
        if carrying {
            ops.push(pickup(&click_kind, None));
            return (ops, false);
        }
        return (ops, input.left_pressed);
    }

    let Some(slot) = hovered else {
        // Panel background: no-op, but a carrying press still enters the drag
        // state machine like vanilla (with no slots covered yet).
        if carrying {
            *drag = Some((click_kind, Vec::new()));
        }
        return (ops, false);
    };

    // Timing-based like vanilla; the server only gathers if it has a cursor
    // item (avoids depending on the round-trip-lagged local carried state).
    let double =
        input.left_pressed && double_click(last_click, slot) && kind.can_take_for_pick_all(slot);

    // Vanilla `mouseClicked` still sends a double click's press when nothing is
    // carried (the crafter toggles a slot on it), then `mouseReleased` gathers;
    // carrying, the press starts a drag that sends nothing.
    if !carrying {
        ops.push(slot_click(&click_kind, slot, input.shift));
    }
    if double && !input.shift {
        ops.push(ClickOperation::PickupAll(PickupAllClick { slot }));
    } else if carrying {
        // Vanilla `mouseClicked` starts the drag with no slots; its
        // `mouseDragged` runs later in the same frame, so a press while the
        // cursor moves covers the slot at once.
        let mut started = (click_kind, Vec::new());
        extend_drag(&mut started, input, hovered, kind, slots, cursor_item);
        *drag = Some(started);
    }
    (ops, false)
}

/// Vanilla `mouseDragged`: on a frame the cursor moved with the drag's button
/// held, the hovered slot joins it if eligible and items remain to share, so
/// the slot set (and split) equals the server's. Returns whether the button
/// is still held.
fn extend_drag(
    drag: &mut DragState,
    input: &ContainerInput,
    hovered: Option<u16>,
    kind: ContainerKind,
    slots: &[ItemStack],
    cursor_item: &ItemStack,
) -> bool {
    let (drag_kind, covered) = drag;
    let held = match drag_kind {
        QuickCraftKind::Left => input.left_held,
        QuickCraftKind::Right => input.right_held,
    };
    if held
        && input.cursor_moved
        && let Some(slot) = hovered
        && !covered.contains(&slot)
        && (cursor_item.count() as usize) > covered.len()
        && menu_click::drag_slot_eligible(kind, slots, cursor_item, slot)
    {
        covered.push(slot);
    }
    held
}

/// Whether a left click on `slot` follows one on it within the double-click
/// time. Vanilla `MouseHandler` times every click from the one before, so
/// this click is kept for the next and a third fast click is a double too.
pub fn double_click(last_click: &mut Option<(u16, Instant)>, slot: u16) -> bool {
    let double = matches!(last_click, Some((s, t)) if *s == slot && t.elapsed().as_millis() <= DOUBLE_CLICK_MS);
    *last_click = Some((slot, Instant::now()));
    double
}

fn pickup(kind: &QuickCraftKind, slot: Option<u16>) -> ClickOperation {
    ClickOperation::Pickup(match kind {
        QuickCraftKind::Left => PickupClick::Left { slot },
        _ => PickupClick::Right { slot },
    })
}

pub(super) fn slot_click(kind: &QuickCraftKind, slot: u16, quick: bool) -> ClickOperation {
    if !quick {
        return pickup(kind, Some(slot));
    }
    ClickOperation::QuickMove(match kind {
        QuickCraftKind::Left => QuickMoveClick::Left { slot },
        _ => QuickMoveClick::Right { slot },
    })
}

fn quick_craft(kind: &QuickCraftKind, status: QuickCraftStatus) -> ClickOperation {
    ClickOperation::QuickCraft(QuickCraftClick {
        kind: *kind,
        status,
    })
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

    use super::*;

    const PANEL: Panel = Panel {
        scale: 1.0,
        ox: 0.0,
        oy: 0.0,
        w: 176.0,
        h: 166.0,
    };

    /// The left button pressed this frame, held, or neither.
    fn left(pressed: bool, held: bool, cursor_moved: bool) -> ContainerInput {
        ContainerInput {
            left_pressed: pressed,
            right_pressed: false,
            middle_pressed: false,
            mouse_pressed: pressed,
            mouse_released: false,
            left_held: held,
            right_held: false,
            cursor_moved,
            shift: false,
            hotbar_swap: None,
            swap_offhand: false,
            throw: false,
            throw_all: false,
        }
    }

    /// The clicks sent for a press on `slot` straight after one, and for its
    /// release, and the time kept for the next click.
    fn double_click_ops(
        kind: ContainerKind,
        slot: u16,
        cursor_item: &ItemStack,
    ) -> (
        Vec<ClickOperation>,
        Vec<ClickOperation>,
        Option<(u16, Instant)>,
    ) {
        let slots = vec![ItemStack::Empty; kind.slot_count()];
        let mut drag = None;
        let mut last_click = Some((slot, Instant::now()));
        let [press, release] = [true, false].map(|down| {
            resolve_gesture(
                &left(down, down, false),
                Some(slot),
                &PANEL,
                (10.0, 10.0),
                kind,
                &slots,
                cursor_item,
                &mut drag,
                &mut last_click,
            )
            .0
        });
        (press, release, last_click)
    }

    #[test]
    fn an_empty_handed_double_click_still_sends_the_press_pickup() {
        let (press, release, _) =
            double_click_ops(ContainerKind::Crafter { disabled: 0 }, 4, &ItemStack::Empty);
        assert!(matches!(
            press.as_slice(),
            [
                ClickOperation::Pickup(PickupClick::Left { slot: Some(4) }),
                ClickOperation::PickupAll(PickupAllClick { slot: 4 }),
            ]
        ));
        assert!(release.is_empty());
    }

    #[test]
    fn a_double_click_on_a_crafting_result_is_a_plain_click() {
        let planks = ItemStack::new(ItemKind::OakPlanks, 4);
        for kind in [ContainerKind::Player, ContainerKind::CraftingTable] {
            let (press, release, _) = double_click_ops(kind, 0, &ItemStack::Empty);
            assert!(matches!(
                press.as_slice(),
                [ClickOperation::Pickup(PickupClick::Left { slot: Some(0) })]
            ));
            assert!(release.is_empty());

            // Carrying the last craft, the click goes out on the release.
            let (press, release, _) = double_click_ops(kind, 0, &planks);
            assert!(press.is_empty());
            assert!(matches!(
                release.as_slice(),
                [ClickOperation::Pickup(PickupClick::Left { slot: Some(0) })]
            ));

            let (press, _, _) = double_click_ops(kind, 1, &planks);
            assert!(matches!(press.as_slice(), [ClickOperation::PickupAll(_)]));
        }
    }

    #[test]
    fn a_double_click_times_the_click_after_it() {
        let (_, _, last_click) = double_click_ops(ContainerKind::Furnace, 4, &ItemStack::Empty);
        assert!(matches!(last_click, Some((4, _))));
    }

    /// 16 cobblestone carried over an empty player inventory.
    fn carrying() -> (Vec<ItemStack>, ItemStack) {
        (
            vec![ItemStack::Empty; ContainerKind::Player.slot_count()],
            ItemStack::new(ItemKind::Cobblestone, 16),
        )
    }

    /// One frame of `input` with the cursor over `slot`, carrying.
    fn drag_frame(
        input: ContainerInput,
        slot: u16,
        drag: &mut Option<DragState>,
    ) -> Vec<ClickOperation> {
        let (slots, carried) = carrying();
        resolve_gesture(
            &input,
            Some(slot),
            &PANEL,
            (10.0, 10.0),
            ContainerKind::Player,
            &slots,
            &carried,
            drag,
            &mut None,
        )
        .0
    }

    /// Whether `drag` draws a preview, and the slot it leaves undrawn.
    fn drawn(drag: &Option<DragState>) -> (bool, Option<u16>) {
        let (slots, carried) = carrying();
        let mut elements = Vec::new();
        let ctx = SlotCtx::new(
            &mut elements,
            &PANEL,
            (10.0, 10.0),
            ContainerKind::Player,
            &slots,
            &carried,
            drag,
        );
        (ctx.preview.is_some(), ctx.hidden)
    }

    #[test]
    fn a_shift_release_while_carrying_quick_moves_the_hovered_slot() {
        let mut drag = None;
        assert!(drag_frame(left(true, true, false), 9, &mut drag).is_empty());
        let release = ContainerInput {
            shift: true,
            ..left(false, false, false)
        };
        assert!(matches!(
            drag_frame(release, 9, &mut drag).as_slice(),
            [ClickOperation::QuickMove(QuickMoveClick::Left { slot: 9 })]
        ));
    }

    #[test]
    fn a_shift_drag_while_carrying_splits_the_stack() {
        let shifted = |pressed, held, moved| ContainerInput {
            shift: true,
            ..left(pressed, held, moved)
        };
        let mut drag = None;
        assert!(drag_frame(shifted(true, true, false), 9, &mut drag).is_empty());
        for slot in [9, 10] {
            assert!(drag_frame(shifted(false, true, true), slot, &mut drag).is_empty());
        }
        let ops = drag_frame(shifted(false, false, false), 10, &mut drag);
        assert_eq!(ops.len(), 4);
        assert!(
            ops.iter()
                .all(|op| matches!(op, ClickOperation::QuickCraft(_)))
        );
    }

    /// Vanilla `mouseClicked` starts a carrying drag with no slots, and
    /// `mouseDragged` adds the hovered slot only when the cursor moves, so a
    /// press held still on one slot previews nothing.
    #[test]
    fn a_drag_covers_a_slot_only_once_the_cursor_moves() {
        let mut drag = None;
        assert!(drag_frame(left(true, true, false), 9, &mut drag).is_empty());
        assert!(drag_frame(left(false, true, false), 9, &mut drag).is_empty());
        assert!(matches!(&drag, Some((_, covered)) if covered.is_empty()));
        assert_eq!(drawn(&drag), (false, None));

        drag_frame(left(false, true, true), 9, &mut drag);
        assert_eq!(drawn(&drag), (false, Some(9)));

        drag_frame(left(false, true, true), 10, &mut drag);
        assert_eq!(drawn(&drag), (true, None));
    }

    /// Vanilla runs `mouseDragged` after the frame's press, so a press while
    /// the cursor moves covers its slot at once, and a press released in the
    /// same frame covers nothing.
    #[test]
    fn a_press_while_moving_covers_its_slot() {
        let mut drag = None;
        drag_frame(left(true, true, true), 9, &mut drag);
        assert!(matches!(&drag, Some((_, covered)) if covered == &[9]));

        let mut drag = None;
        drag_frame(left(true, false, true), 9, &mut drag);
        assert!(matches!(&drag, Some((_, covered)) if covered.is_empty()));
    }

    /// Vanilla `quickCraftToSlots` sends any covered drag, one slot too; the
    /// server makes that a click.
    #[test]
    fn a_one_slot_drag_is_sent_as_a_drag() {
        let mut drag = Some((QuickCraftKind::Left, vec![9]));
        let ops = drag_frame(left(false, false, false), 9, &mut drag);
        assert!(matches!(
            ops.as_slice(),
            [
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::Start,
                    ..
                }),
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::Add { slot: 9 },
                    ..
                }),
                ClickOperation::QuickCraft(QuickCraftClick {
                    status: QuickCraftStatus::End,
                    ..
                }),
            ]
        ));
        assert!(drag.is_none());
    }
}
