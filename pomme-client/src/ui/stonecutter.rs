//! The stonecutter screen (vanilla `StonecutterScreen` + `StonecutterMenu`):
//! the input slot 0 and result slot 1, player inventory 2..29, hotbar 29..38.
//! The recipes the input makes are listed from the synced stonecutter recipes
//! and picked with a menu button; the server's selected index arrives as menu
//! data value 0.

use std::time::Instant;

use pomme_item::ItemStack;

use super::common::{SLOT_SIZE, push_item_glyph, push_stack_tooltip};
use super::container::{
    ContainerInput, ContainerResult, DragState, GridScroll, ScrollGrid, SlotCtx, gesture_result,
    push_cursor_stack, push_panel,
};
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::recipe::RecipeBookState;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::block::item_model::ItemHolder;

/// The cells `StonecutterScreen.mouseClicked` tests for a recipe.
const RECIPES: ScrollGrid = ScrollGrid {
    origin: (52.0, 14.0),
    cell: (16.0, 18.0),
    rows: 3,
    scroller_y: 15.0,
    track_height: 54.0,
};
/// The slots' positions (`StonecutterMenu`'s input and result).
const SLOTS: [(f32, f32); 2] = [(20.0, 33.0), (143.0, 33.0)];

/// What the screen keeps between frames.
#[derive(Default)]
pub struct StonecutterState {
    scroll: GridScroll,
    /// `StonecutterMenu.input`: the item the recipes were listed for.
    input: Option<pomme_registry::builtin::ItemKind>,
    /// `StonecutterMenu.recipesForInput`: each recipe's output.
    options: Vec<ItemStack>,
}

impl StonecutterState {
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
        self.scroll.reset();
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
}

/// The recipe button `extractButtons` hovers, its item drawn at its top:
/// the cell two units down.
fn recipe_button(pos: usize) -> [f32; 4] {
    let [x, y, w, h] = RECIPES.cell(pos);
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
    let button = state
        .scroll
        .update(&RECIPES, &panel, cursor, input, scroll, recipes, |index| {
            click_menu_button(index, recipes, &mut data[0], &mut slots[1])
        });
    // TODO: the hand, resize and not-allowed cursors over the scroller.
    let first = state.scroll.first();
    let shown = state
        .options
        .iter()
        .enumerate()
        .skip(first)
        .take(RECIPES.shown())
        .map(|(index, option)| (index, index - first, option))
        .collect::<Vec<_>>();

    state.scroll.push_scroller(
        elements,
        &RECIPES,
        &panel,
        recipes,
        [
            SpriteId::StonecutterScroller,
            SpriteId::StonecutterScrollerDisabled,
        ],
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
        ContainerResult::consumed(hovered)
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
        assert_eq!(RECIPES.offscreen_rows(0), 0);
        assert_eq!(RECIPES.offscreen_rows(12), 0);
        assert_eq!(RECIPES.offscreen_rows(13), 1);
        assert_eq!(RECIPES.offscreen_rows(20), 2);
    }

    #[test]
    fn scrolling_snaps_to_a_whole_row() {
        let mut scroll = GridScroll::default();
        let mut first_at = |offs| {
            scroll.scroll_to(&RECIPES, offs, 20);
            scroll.first()
        };
        assert_eq!(first_at(0.2), 0);
        assert_eq!(first_at(0.25), 4);
        assert_eq!(first_at(7.0), 8);
        assert_eq!(first_at(-1.0), 0);
    }

    #[test]
    fn recipe_cells_lay_out_four_across_above_their_buttons() {
        assert_eq!(RECIPES.cell(0), [52.0, 14.0, 16.0, 18.0]);
        assert_eq!(RECIPES.cell(5), [68.0, 32.0, 16.0, 18.0]);
        assert_eq!(RECIPES.cell(11), [100.0, 50.0, 16.0, 18.0]);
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
        state.scroll.scroll_to(&RECIPES, 1.0, 20);
        slots[0] = stone(3);
        state.input_set(&mut slots, &mut selected, &book);
        assert_eq!(
            (state.scroll.first(), selected, &slots[1]),
            (0, 2, &bricks())
        );
    }
}
