//! The stonecutter screen (vanilla `StonecutterScreen` + `StonecutterMenu`):
//! the input slot 0 and result slot 1, player inventory 2..29, hotbar 29..38.
//! The recipes the input makes are listed from the synced stonecutter recipes
//! and picked with a menu button; the server's selected index arrives as menu
//! data value 0.

use std::time::Instant;

use pomme_item::ItemStack;

use super::common::{SLOT_SIZE, hit_test, push_item_glyph, push_tooltip_lines};
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::recipe::RecipeBookState;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};

/// `StonecutterScreen.RECIPES_X` and `RECIPES_Y`.
const RECIPES_ORIGIN: (f32, f32) = (52.0, 14.0);
/// `StonecutterScreen.RECIPES_COLUMNS` and `RECIPES_ROWS`.
const COLUMNS: usize = 4;
const ROWS: usize = 3;
/// `StonecutterScreen.RECIPES_IMAGE_SIZE_WIDTH` and `_HEIGHT`.
const RECIPE_SIZE: (f32, f32) = (16.0, 18.0);
/// `StonecutterScreen.SCROLLER_X`, `SCROLLER_Y`, `SCROLLER_WIDTH` and
/// `SCROLLER_HEIGHT`.
const SCROLLER: [f32; 4] = [119.0, 15.0, 12.0, 15.0];
/// `StonecutterScreen.SCROLLER_FULL_HEIGHT`.
const SCROLLER_FULL_HEIGHT: f32 = 54.0;
/// The slots' positions (`StonecutterMenu`'s input and result).
const SLOTS: [(f32, f32); 2] = [(20.0, 33.0), (143.0, 33.0)];

/// The scrolling the screen keeps between frames.
#[derive(Default)]
pub struct StonecutterState {
    /// `StonecutterScreen.scrollOffs`.
    scroll_offs: f32,
    /// `startIndex`: the first recipe shown, a whole row in.
    start_index: usize,
    /// Whether the scroller is held.
    scrolling: bool,
}

impl StonecutterState {
    /// `StonecutterScreen.getOffscreenRows`.
    fn offscreen_rows(recipes: usize) -> usize {
        recipes.div_ceil(COLUMNS).saturating_sub(ROWS)
    }

    /// `StonecutterScreen.isScrollBarActive`.
    fn scroll_bar_active(recipes: usize) -> bool {
        recipes > COLUMNS * ROWS
    }

    /// `containerChanged` with no recipes to list: back to the top.
    fn reset(&mut self) {
        self.scroll_offs = 0.0;
        self.start_index = 0;
    }

    /// The scroll position as the first recipe shown, as `mouseDragged` and
    /// `mouseScrolled` set it.
    fn scrolled_to(&mut self, scroll_offs: f32, recipes: usize) {
        self.scroll_offs = scroll_offs.clamp(0.0, 1.0);
        let rows = Self::offscreen_rows(recipes) as f32;
        self.start_index = (self.scroll_offs * rows + 0.5) as usize * COLUMNS;
    }
}

/// A recipe button's GUI-unit `[x, y, w, h]` at `pos` places from the first
/// shown, over the item's 16x16 at `y + 1`.
fn recipe_button(pos: usize) -> [f32; 4] {
    [
        RECIPES_ORIGIN.0 + (pos % COLUMNS) as f32 * RECIPE_SIZE.0,
        RECIPES_ORIGIN.1 + (pos / COLUMNS) as f32 * RECIPE_SIZE.1 + 2.0,
        RECIPE_SIZE.0,
        RECIPE_SIZE.1,
    ]
}

fn in_panel(panel: &Panel, cursor: (f32, f32), [x, y, w, h]: [f32; 4]) -> bool {
    let s = panel.scale;
    hit_test(cursor, [panel.ox + x * s, panel.oy + y * s, w * s, h * s])
}

#[allow(clippy::too_many_arguments)]
pub fn build_stonecutter(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    scroll: f32,
    kind: ContainerKind,
    slots: &[ItemStack],
    data: &[i16],
    title: &str,
    state: &mut StonecutterState,
    book: &RecipeBookState,
    registries: &crate::net::registry_holder::RegistryHolder,
    advanced_tooltips: bool,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> ContainerResult {
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::StonecutterBackground,
    );
    panel.label(elements, 8.0, 6.0, title);
    panel.inventory_label(elements, 72.0);

    let item = |num: usize| slots.get(num).unwrap_or(&ItemStack::Empty);
    let options = item(0).as_present().map_or_else(Vec::new, |stack| {
        crate::ui::recipe_book::stonecutter_options(book, stack)
    });
    if options.is_empty() {
        state.reset();
    }
    let active = StonecutterState::scroll_bar_active(options.len());

    // `mouseReleased`, `mouseDragged` and `mouseScrolled`.
    if !input.left_held {
        state.scrolling = false;
    }
    if active {
        if state.scrolling && input.left_held && input.cursor_moved {
            let top = panel.oy + RECIPES_ORIGIN.1 * panel.scale;
            let height = SCROLLER_FULL_HEIGHT * panel.scale;
            let grip = 7.5 * panel.scale;
            state.scrolled_to(
                (cursor.1 - top - grip) / (height - 2.0 * grip),
                options.len(),
            );
        }
        if scroll != 0.0 {
            let rows = StonecutterState::offscreen_rows(options.len()) as f32;
            state.scrolled_to(state.scroll_offs - scroll / rows, options.len());
        }
    }

    let mut button = None;
    let shown = options
        .iter()
        .enumerate()
        .skip(state.start_index)
        .take(COLUMNS * ROWS)
        .map(|(index, option)| (index, index - state.start_index, option))
        .collect::<Vec<_>>();
    if input.left_pressed {
        button = shown
            .iter()
            .find(|&&(_, pos, _)| in_panel(&panel, cursor, recipe_button(pos)))
            .map(|&(index, _, _)| index as u32);
        if button.is_none()
            && in_panel(
                &panel,
                cursor,
                [SCROLLER[0], 9.0, SCROLLER[2], SCROLLER_FULL_HEIGHT],
            )
        {
            state.scrolling = true;
        }
    }

    let [scroller_x, scroller_y, scroller_w, scroller_h] = SCROLLER;
    panel.image(
        elements,
        if active {
            SpriteId::StonecutterScroller
        } else {
            SpriteId::StonecutterScrollerDisabled
        },
        scroller_x,
        scroller_y + (41.0 * state.scroll_offs).trunc(),
        scroller_w,
        scroller_h,
    );

    let selected = usize::try_from(data[0]).ok();
    let mut hovered_option = None;
    for &(index, pos, option) in &shown {
        let rect = recipe_button(pos);
        let hovering = in_panel(&panel, cursor, rect);
        let sprite = if selected == Some(index) {
            SpriteId::StonecutterRecipeSelected
        } else if hovering {
            SpriteId::StonecutterRecipeHighlighted
        } else {
            SpriteId::StonecutterRecipe
        };
        panel.image(elements, sprite, rect[0], rect[1] - 1.0, rect[2], rect[3]);
        if let ItemStack::Present(stack) = option {
            // `GuiGraphics.fakeItem`: no count, though a slab makes two.
            let size = SLOT_SIZE * panel.scale;
            push_item_glyph(
                elements,
                [
                    panel.ox + rect[0] * panel.scale,
                    panel.oy + rect[1] * panel.scale,
                    size,
                    size,
                ],
                item_resource_name(stack.kind),
                Some(stack),
                true,
            );
            if hovering {
                hovered_option = Some(stack);
            }
        }
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 2, 29, 84.0);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        ctx.slot(x, y, item(num), None, num as u16);
    }
    let (hovered, shown_cursor) = ctx.finish(cursor_item);

    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

    // `extractTooltip`: the option under the cursor, unless a slot is.
    if hovered.is_none()
        && cursor_item.is_empty()
        && let Some(stack) = hovered_option
    {
        let lines = crate::ui::chat::stack_tooltip_lines(stack, registries, advanced_tooltips);
        if !lines.is_empty() {
            push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, lines);
        }
    }

    let mut result = gesture_result(
        input,
        hovered,
        &panel,
        cursor,
        kind,
        slots,
        cursor_item,
        drag,
        last_click,
    );
    result.button = button;
    result.pointer = button.is_some()
        || shown
            .iter()
            .any(|&(_, pos, _)| in_panel(&panel, cursor, recipe_button(pos)));
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_scroller_rows_are_the_recipes_past_the_three_shown() {
        assert_eq!(StonecutterState::offscreen_rows(0), 0);
        assert_eq!(StonecutterState::offscreen_rows(12), 0);
        assert_eq!(StonecutterState::offscreen_rows(13), 1);
        assert_eq!(StonecutterState::offscreen_rows(20), 2);
        assert!(!StonecutterState::scroll_bar_active(12));
        assert!(StonecutterState::scroll_bar_active(13));
    }

    #[test]
    fn scrolling_snaps_to_a_whole_row() {
        let mut state = StonecutterState::default();
        state.scrolled_to(0.2, 20);
        assert_eq!(state.start_index, 0);
        state.scrolled_to(0.25, 20);
        assert_eq!(state.start_index, 4);
        state.scrolled_to(7.0, 20);
        assert_eq!((state.scroll_offs, state.start_index), (1.0, 8));
        state.scrolled_to(-1.0, 20);
        assert_eq!((state.scroll_offs, state.start_index), (0.0, 0));
    }

    #[test]
    fn recipe_buttons_lay_out_four_across() {
        assert_eq!(recipe_button(0), [52.0, 16.0, 16.0, 18.0]);
        assert_eq!(recipe_button(5), [68.0, 34.0, 16.0, 18.0]);
        assert_eq!(recipe_button(11), [100.0, 52.0, 16.0, 18.0]);
    }
}
