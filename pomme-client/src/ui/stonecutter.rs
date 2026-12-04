//! The stonecutter screen (vanilla `StonecutterScreen` + `StonecutterMenu`):
//! the input slot 0 and result slot 1, player inventory 2..29, hotbar 29..38.
//! The recipes the input makes are listed from the synced stonecutter recipes
//! and picked with a menu button; the server's selected index arrives as menu
//! data value 0.

use std::time::Instant;

use pomme_item::ItemStack;

use super::common::{SLOT_SIZE, push_item_glyph, push_stack_tooltip};
use super::container::{
    ContainerInput, ContainerResult, DragState, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::recipe::RecipeBookState;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::block::item_model::ItemHolder;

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

/// What the screen keeps between frames.
#[derive(Default)]
pub struct StonecutterState {
    /// `StonecutterScreen.scrollOffs`.
    scroll_offs: f32,
    /// `startIndex`: the first recipe shown, a whole row in.
    start_index: usize,
    /// Whether the scroller is held.
    scrolling: bool,
    /// `StonecutterMenu.input`: the item the recipes were listed for.
    input: Option<pomme_registry::builtin::ItemKind>,
    /// `StonecutterMenu.recipesForInput`: each recipe's output.
    options: Vec<ItemStack>,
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

    /// The input slot just set, as its listeners run: `StonecutterScreen`'s
    /// `containerChanged` scrolls back to the top, and `StonecutterMenu`'s
    /// `slotsChanged`, for a new item, selects no recipe, empties the result
    /// and lists the item's recipes.
    pub fn input_set(
        &mut self,
        slots: &mut [ItemStack],
        selected: &mut i16,
        book: &RecipeBookState,
    ) {
        self.scroll_offs = 0.0;
        self.start_index = 0;
        let input = slots[0].as_present();
        let kind = input.map(|stack| stack.kind);
        if kind != self.input {
            self.input = kind;
            self.options = input.map_or_else(Vec::new, |stack| {
                crate::ui::recipe_book::stonecutter_options(book, stack)
            });
            *selected = -1;
            slots[1] = ItemStack::Empty;
        }
    }

    /// The scroll position as the first recipe shown, as `mouseDragged` and
    /// `mouseScrolled` set it.
    fn scrolled_to(&mut self, scroll_offs: f32, recipes: usize) {
        self.scroll_offs = scroll_offs.clamp(0.0, 1.0);
        let rows = Self::offscreen_rows(recipes) as f32;
        self.start_index = (self.scroll_offs * rows + 0.5) as usize * COLUMNS;
    }
}

/// The GUI-unit `[x, y, w, h]` `mouseClicked` tests for the recipe `pos`
/// places from the first shown.
fn recipe_cell(pos: usize) -> [f32; 4] {
    [
        RECIPES_ORIGIN.0 + (pos % COLUMNS) as f32 * RECIPE_SIZE.0,
        RECIPES_ORIGIN.1 + (pos / COLUMNS) as f32 * RECIPE_SIZE.1,
        RECIPE_SIZE.0,
        RECIPE_SIZE.1,
    ]
}

/// The recipe button `extractButtons` hovers, its item drawn at its top:
/// the cell two units down.
fn recipe_button(pos: usize) -> [f32; 4] {
    let [x, y, w, h] = recipe_cell(pos);
    [x, y + 2.0, w, h]
}

/// `StonecutterMenu.clickMenuButton` on the client, which holds no recipe to
/// assemble: picking one selects it and empties the result. False for the
/// recipe already selected, which sends nothing.
fn click_menu_button(
    index: usize,
    recipes: usize,
    selected: &mut i16,
    result: &mut ItemStack,
) -> bool {
    if usize::try_from(*selected).ok() == Some(index) {
        return false;
    }
    if index < recipes {
        *selected = index as i16;
        *result = ItemStack::Empty;
    }
    true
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
    slots: &mut [ItemStack],
    data: &mut [i16],
    title: &str,
    state: &mut StonecutterState,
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
    // `titleLabelY`, a unit above the other screens'.
    panel.label(elements, 8.0, 5.0, title);
    panel.inventory_label(elements, 72.0);

    let recipes = state.options.len();
    // `displayRecipes`: an input with recipes.
    let display = recipes > 0;
    let active = display && StonecutterState::scroll_bar_active(recipes);

    // `mouseDragged` and `mouseScrolled`.
    if active {
        if state.scrolling && input.cursor_moved {
            let top = panel.oy + RECIPES_ORIGIN.1 * panel.scale;
            let height = SCROLLER_FULL_HEIGHT * panel.scale;
            let grip = 7.5 * panel.scale;
            state.scrolled_to((cursor.1 - top - grip) / (height - 2.0 * grip), recipes);
        }
        if scroll != 0.0 {
            let rows = StonecutterState::offscreen_rows(recipes) as f32;
            state.scrolled_to(state.scroll_offs - scroll / rows, recipes);
        }
    }

    // `mouseClicked`, for any mouse button: every cell is tried, a picked
    // one consumes the click.
    let mut button = None;
    if display && (input.left_pressed || input.right_pressed || input.mouse_pressed) {
        button = (0..COLUMNS * ROWS)
            .find(|&pos| {
                panel.holds(cursor, recipe_cell(pos))
                    && click_menu_button(
                        state.start_index + pos,
                        recipes,
                        &mut data[0],
                        &mut slots[1],
                    )
            })
            .map(|pos| (state.start_index + pos) as u32);
        if button.is_none()
            && panel.holds(
                cursor,
                [SCROLLER[0], 9.0, SCROLLER[2], SCROLLER_FULL_HEIGHT],
            )
        {
            state.scrolling = true;
        }
    }
    // `mouseReleased`, after the press so a click within a frame ends too.
    if input.mouse_released {
        state.scrolling = false;
    }
    // TODO: the hand, resize and not-allowed cursors over the scroller.
    let shown = state
        .options
        .iter()
        .enumerate()
        .skip(state.start_index)
        .take(if display { COLUMNS * ROWS } else { 0 })
        .map(|(index, option)| (index, index - state.start_index, option))
        .collect::<Vec<_>>();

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
    let mut pointer = false;
    for &(index, pos, option) in &shown {
        let rect = recipe_button(pos);
        let hovering = panel.holds(cursor, rect);
        let texture = [rect[0], rect[1] - 1.0, rect[2], rect[3]];
        // `extractButtons` asks for the hand over each drawn button.
        pointer |= panel.holds(cursor, texture);
        let sprite = if selected == Some(index) {
            SpriteId::StonecutterRecipeSelected
        } else if hovering {
            SpriteId::StonecutterRecipeHighlighted
        } else {
            SpriteId::StonecutterRecipe
        };
        let [x, y, w, h] = texture;
        panel.image(elements, sprite, x, y, w, h);
        if let ItemStack::Present(stack) = option {
            // `graphics.item`: no count, though a slab makes two.
            push_item_glyph(
                elements,
                panel.rect([rect[0], rect[1], SLOT_SIZE, SLOT_SIZE]),
                item_resource_name(stack.kind),
                Some(stack),
                Some(ItemHolder::RIGHT_HANDED),
            );
            if hovering {
                hovered_option = Some(stack);
            }
        }
    }

    let slots = &*slots;
    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 2, 29, 84.0);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        ctx.slot(x, y, &slots[num], None, num as u16);
    }
    let (hovered, shown_cursor) = ctx.finish(cursor_item);

    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

    // `extractTooltip`: the option under the cursor, carried stack or not.
    if hovered.is_none()
        && let Some(stack) = hovered_option
    {
        push_stack_tooltip(
            elements,
            stack,
            registries,
            advanced_tooltips,
            cursor,
            screen_w,
            screen_h,
            gs,
        );
    }

    let mut result = if button.is_some() {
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
    result.button = button;
    result.pointer = pointer;
    result
}

#[cfg(test)]
mod tests {
    use pomme_registry::builtin::ItemKind;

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
    fn recipe_cells_lay_out_four_across_above_their_buttons() {
        assert_eq!(recipe_cell(0), [52.0, 14.0, 16.0, 18.0]);
        assert_eq!(recipe_cell(5), [68.0, 32.0, 16.0, 18.0]);
        assert_eq!(recipe_cell(11), [100.0, 50.0, 16.0, 18.0]);
        assert_eq!(recipe_button(5), [68.0, 34.0, 16.0, 18.0]);
    }

    /// Picking selects a listed recipe and empties the result; an empty cell
    /// still sends, the selected recipe doesn't.
    #[test]
    fn picking_a_recipe_selects_it_unless_it_is_already() {
        let mut selected = -1;
        let mut result = ItemStack::new(ItemKind::StoneBricks, 1);
        assert!(click_menu_button(1, 3, &mut selected, &mut result));
        assert_eq!((selected, &result), (1, &ItemStack::Empty));
        assert!(!click_menu_button(1, 3, &mut selected, &mut result));
        assert!(click_menu_button(7, 3, &mut selected, &mut result));
        assert_eq!(selected, 1);
    }

    /// A new input item resets the scroll, the selection and the result; a
    /// count change resets only the scroll.
    #[test]
    fn a_new_input_resets_the_scroll_and_selection() {
        let book = RecipeBookState::default();
        let bricks = || ItemStack::new(ItemKind::StoneBricks, 1);
        let stone = |count| ItemStack::new(ItemKind::Stone, count);
        let mut state = StonecutterState::default();
        let mut slots = vec![stone(4), bricks()];
        let mut selected = 2;
        state.input_set(&mut slots, &mut selected, &book);
        assert_eq!((selected, &slots[1]), (-1, &ItemStack::Empty));
        (selected, slots[1]) = (2, bricks());
        state.scrolled_to(1.0, 20);
        slots[0] = stone(3);
        state.input_set(&mut slots, &mut selected, &book);
        assert_eq!((state.start_index, selected, &slots[1]), (0, 2, &bricks()));
    }
}
