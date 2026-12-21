//! The cartography table screen (vanilla `CartographyTableScreen` +
//! `CartographyTableMenu`): the map slot 0, the additional slot 1 and the
//! result slot 2, player inventory 3..30, hotbar 30..39.

use std::time::Instant;

use pomme_item::ItemStack;
use pomme_registry::builtin::ItemKind;

use super::container::{
    ContainerInput, ContainerResult, DragState, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};

/// `CartographyTableMenu`'s map, additional and result slots.
const SLOTS: [(f32, f32); 3] = [(15.0, 15.0), (15.0, 52.0), (145.0, 39.0)];
const MAP_SLOT: usize = 0;
const ADDITIONAL_SLOT: usize = 1;
const RESULT_SLOT: usize = 2;
const SLOT_MAIN_BASE: u16 = 3;
const SLOT_HOTBAR_BASE: u16 = 30;

/// `CartographyTableMenu.slotsChanged` on the client, whose `access` runs
/// nothing: a result with an input gone is cleared.
pub fn slots_changed(slots: &mut [ItemStack]) {
    if slots[RESULT_SLOT].is_present()
        && (slots[MAP_SLOT].is_empty() || slots[ADDITIONAL_SLOT].is_empty())
    {
        slots[RESULT_SLOT] = ItemStack::Empty;
    }
}

/// `CartographyTableScreen.extractResultingMap`'s frames for the additional
/// item, in draw order, each at a GUI-unit `[x, y, w, h]`.
// TODO: `MapItemSavedData`, which the client doesn't keep: the map drawn in
// each frame (`extractMap`), and for a locked map, or one paper can't scale
// (not `EXTENDABLE_MAPS` or at scale 4), the error sprite and the plain
// frame instead of the scaled one.
fn resulting_map_frames(additional: Option<ItemKind>) -> Vec<(SpriteId, [f32; 4])> {
    let map = (SpriteId::CartographyTableMap, [67.0, 13.0, 66.0, 66.0]);
    match additional {
        Some(ItemKind::Paper) => vec![(
            SpriteId::CartographyTableScaledMap,
            [67.0, 13.0, 66.0, 66.0],
        )],
        Some(ItemKind::Map) => vec![
            (
                SpriteId::CartographyTableDuplicatedMap,
                [83.0, 13.0, 50.0, 66.0],
            ),
            (
                SpriteId::CartographyTableDuplicatedMap,
                [67.0, 29.0, 50.0, 66.0],
            ),
        ],
        Some(ItemKind::GlassPane) => vec![
            map,
            (SpriteId::CartographyTableLocked, [118.0, 60.0, 10.0, 14.0]),
        ],
        _ => vec![map],
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_cartography_table(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    slots: &[ItemStack],
    title: &str,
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
        SpriteId::CartographyTableBackground,
    );
    // `titleLabelY`, two units above the other screens'.
    panel.label(elements, 8.0, 4.0, title);
    panel.inventory_label(elements, 72.0);

    let additional = slots[ADDITIONAL_SLOT].as_present().map(|stack| stack.kind);
    for (sprite, [x, y, w, h]) in resulting_map_frames(additional) {
        panel.image(elements, sprite, x, y, w, h);
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        ctx.slot(x, y, &slots[num], None, num as u16);
    }
    ctx.player_rows(slots, SLOT_MAIN_BASE, SLOT_HOTBAR_BASE, 84.0);
    let (hovered, shown_cursor) = ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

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
}

#[cfg(test)]
mod tests {
    use super::*;

    fn slots(map: bool, additional: bool, result: bool) -> Vec<ItemStack> {
        let stack = |present, kind| {
            if present {
                ItemStack::new(kind, 1)
            } else {
                ItemStack::Empty
            }
        };
        vec![
            stack(map, ItemKind::FilledMap),
            stack(additional, ItemKind::Map),
            stack(result, ItemKind::FilledMap),
        ]
    }

    #[test]
    fn the_result_clears_once_an_input_is_gone() {
        for (map, additional) in [(false, true), (true, false), (false, false)] {
            let mut menu = slots(map, additional, true);
            slots_changed(&mut menu);
            assert_eq!(menu, slots(map, additional, false));
        }
        let mut menu = slots(true, true, true);
        slots_changed(&mut menu);
        assert_eq!(menu, slots(true, true, true));
    }

    #[test]
    fn each_additional_item_frames_the_result_its_own_way() {
        let sprites = |additional| {
            resulting_map_frames(additional)
                .into_iter()
                .map(|(sprite, _)| sprite)
                .collect::<Vec<_>>()
        };
        assert_eq!(sprites(None), [SpriteId::CartographyTableMap]);
        assert_eq!(
            sprites(Some(ItemKind::Paper)),
            [SpriteId::CartographyTableScaledMap]
        );
        assert_eq!(
            sprites(Some(ItemKind::Map)),
            [SpriteId::CartographyTableDuplicatedMap; 2]
        );
        assert_eq!(
            sprites(Some(ItemKind::GlassPane)),
            [
                SpriteId::CartographyTableMap,
                SpriteId::CartographyTableLocked
            ]
        );
    }
}
