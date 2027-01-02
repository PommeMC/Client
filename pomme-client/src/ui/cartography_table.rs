//! The cartography table screen (vanilla `CartographyTableScreen` +
//! `CartographyTableMenu`): the map slot 0, the additional slot 1 and the
//! result slot 2, player inventory 3..30, hotbar 30..39.

use std::f32::consts::TAU;
use std::time::Instant;

use pomme_item::ItemStack;
use pomme_item::components::MapId;
use pomme_protocol::map::DECORATION_TYPES;
use pomme_registry::builtin::ItemKind;

use super::common::FONT_SIZE;
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use super::text::{TextSpan, argb32};
use crate::player::menu_click::{
    CARTOGRAPHY_ADDITIONAL_SLOT, CARTOGRAPHY_MAP_SLOT, CARTOGRAPHY_RESULT_SLOT, ContainerKind,
};
use crate::recipe::ItemTags;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::map_data::{MAP_SIZE, MAX_SCALE, MapData, MapStore};

/// `CartographyTableMenu`'s map, additional and result slots.
const SLOTS: [(f32, f32); 3] = [(15.0, 15.0), (15.0, 52.0), (145.0, 39.0)];

/// `CartographyTableMenu.slotsChanged` on the client, whose `access` runs
/// nothing: a result with an input gone is cleared.
pub fn slots_changed(slots: &mut [ItemStack]) {
    if slots[CARTOGRAPHY_MAP_SLOT].is_empty() || slots[CARTOGRAPHY_ADDITIONAL_SLOT].is_empty() {
        slots[CARTOGRAPHY_RESULT_SLOT] = ItemStack::Empty;
    }
}

/// What `CartographyTableScreen.extractResultingMap` draws, in order, in
/// GUI units.
#[derive(Clone, Copy, Debug, PartialEq)]
enum ResultDraw {
    Sprite(SpriteId, [f32; 4]),
    /// `extractMap`: the map at `(x, y)`, `scale` units per map pixel.
    Map {
        x: f32,
        y: f32,
        scale: f32,
    },
}

/// `CartographyTableScreen.extractResultingMap` for the additional item;
/// `locked` is a map paper can't scale or that is already locked.
fn resulting_map(additional: Option<ItemKind>, locked: bool) -> Vec<ResultDraw> {
    use ResultDraw::{Map, Sprite};
    let map = [
        Sprite(SpriteId::CartographyTableMap, [67.0, 13.0, 66.0, 66.0]),
        Map {
            x: 71.0,
            y: 17.0,
            scale: 0.45,
        },
    ];
    match additional {
        Some(ItemKind::Paper) if !locked => vec![
            Sprite(
                SpriteId::CartographyTableScaledMap,
                [67.0, 13.0, 66.0, 66.0],
            ),
            Map {
                x: 85.0,
                y: 31.0,
                scale: 0.226,
            },
        ],
        Some(ItemKind::Map) => vec![
            Sprite(
                SpriteId::CartographyTableDuplicatedMap,
                [83.0, 13.0, 50.0, 66.0],
            ),
            Map {
                x: 86.0,
                y: 16.0,
                scale: 0.34,
            },
            Sprite(
                SpriteId::CartographyTableDuplicatedMap,
                [67.0, 29.0, 50.0, 66.0],
            ),
            Map {
                x: 70.0,
                y: 32.0,
                scale: 0.34,
            },
        ],
        Some(ItemKind::GlassPane) => [
            &map[..],
            &[Sprite(
                SpriteId::CartographyTableLocked,
                [118.0, 60.0, 10.0, 14.0],
            )],
        ]
        .concat(),
        _ => map.to_vec(),
    }
}

/// `CartographyTableScreen.extractBackground`'s checks on the map in slot
/// 0: whether the result shows locked, and how many error sprites it draws.
fn map_state(
    map: &ItemStack,
    data: Option<&MapData>,
    additional: Option<ItemKind>,
    item_tags: &ItemTags,
) -> (bool, usize) {
    let Some(data) = data else {
        return (false, 0);
    };
    let scaling = additional == Some(ItemKind::Paper);
    let locking = additional == Some(ItemKind::GlassPane);
    let mut errors = 0;
    if data.locked && (scaling || locking) {
        errors += 1;
    }
    let unscalable = scaling
        && (!map
            .as_present()
            .is_some_and(|stack| item_tags.is_tagged("extendable_maps", stack.kind))
            || data.scale >= MAX_SCALE);
    if unscalable {
        errors += 1;
    }
    (data.locked || unscalable, errors)
}

/// `GuiGraphicsExtractor.map`: the map's colours, then each decoration
/// shown on item frames, with its name below it.
fn push_map(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    (id, data): (i32, &MapData),
    [x, y, scale]: [f32; 3],
    spans_width: &dyn Fn(&[TextSpan], f32) -> f32,
) {
    let [ox, oy, size, _] = panel.rect([x, y, MAP_SIZE as f32 * scale, 0.0]);
    let px = size / MAP_SIZE as f32;
    elements.push(MenuElement::Map {
        x: ox,
        y: oy,
        size,
        id,
    });
    let half = MAP_SIZE as f32 / 2.0;
    for decoration in &data.decorations {
        let shown = DECORATION_TYPES
            .get(decoration.kind as usize)
            .is_some_and(|kind| kind.show_on_item_frame);
        if !shown {
            continue;
        }
        let cx = f32::from(decoration.x) / 2.0 + half;
        let cy = f32::from(decoration.y) / 2.0 + half;
        elements.push(MenuElement::MapDecoration {
            kind: decoration.kind as u8,
            x: ox + (cx - 4.5) * px,
            y: oy + (cy - 3.5) * px,
            size: 8.0 * px,
            pivot: (ox + cx * px, oy + cy * px),
            rotation: f32::from(decoration.rot) * TAU / 16.0,
        });
        if let Some(name) = &decoration.name {
            let width = spans_width(name, FONT_SIZE);
            let name_scale = (25.0 / width).clamp(0.0, 6.0 / 9.0);
            let x = ox + (cx - width * name_scale / 2.0) * px;
            let y = oy + (cy + 4.0) * px;
            let text_px = name_scale * px;
            // `PreparedTextBuilder.markBackground`.
            elements.push(MenuElement::Rect {
                x: x - text_px,
                y: y - text_px,
                w: (width + 1.0) * text_px,
                h: 10.0 * text_px,
                corner_radius: 0.0,
                color: argb32(0x8000_0000),
            });
            elements.push(MenuElement::McText {
                x,
                y,
                spans: name.clone(),
                scale: FONT_SIZE * text_px,
                centered: false,
                shadow: false,
            });
        }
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
    maps: &MapStore,
    item_tags: &ItemTags,
    spans_width: &dyn Fn(&[TextSpan], f32) -> f32,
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

    let additional = slots[CARTOGRAPHY_ADDITIONAL_SLOT]
        .as_present()
        .map(|stack| stack.kind);
    let map = &slots[CARTOGRAPHY_MAP_SLOT];
    let shown = map
        .component::<MapId>()
        .and_then(|MapId { id }| Some((id, maps.get(id)?)));
    let (locked, errors) = map_state(map, shown.map(|(_, data)| data), additional, item_tags);
    for _ in 0..errors {
        panel.image(
            elements,
            SpriteId::CartographyTableError,
            35.0,
            31.0,
            28.0,
            21.0,
        );
    }
    for draw in resulting_map(additional, locked) {
        match draw {
            ResultDraw::Sprite(sprite, [x, y, w, h]) => panel.image(elements, sprite, x, y, w, h),
            ResultDraw::Map { x, y, scale } => {
                if let Some(shown) = shown {
                    push_map(elements, &panel, shown, [x, y, scale], spans_width);
                }
            }
        }
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        ctx.slot(x, y, &slots[num], None, num as u16);
    }
    ctx.player_rows(
        slots,
        kind.inv_start() as u16,
        kind.hotbar_menu_slot(0),
        84.0,
    );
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
    use crate::world::map_data::fixtures::blank_update;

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
        let sprites = |additional, locked| {
            resulting_map(additional, locked)
                .into_iter()
                .filter_map(|draw| match draw {
                    ResultDraw::Sprite(sprite, _) => Some(sprite),
                    ResultDraw::Map { .. } => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(sprites(None, false), [SpriteId::CartographyTableMap]);
        assert_eq!(
            sprites(Some(ItemKind::Paper), false),
            [SpriteId::CartographyTableScaledMap]
        );
        assert_eq!(
            sprites(Some(ItemKind::Paper), true),
            [SpriteId::CartographyTableMap]
        );
        assert_eq!(
            sprites(Some(ItemKind::Map), true),
            [SpriteId::CartographyTableDuplicatedMap; 2]
        );
        assert_eq!(
            sprites(Some(ItemKind::GlassPane), false),
            [
                SpriteId::CartographyTableMap,
                SpriteId::CartographyTableLocked
            ]
        );
    }

    fn stored_map(scale: i8, locked: bool) -> MapStore {
        let mut maps = MapStore::default();
        maps.apply(blank_update(1, scale, locked));
        maps
    }

    #[test]
    fn paper_errors_on_a_locked_or_full_scale_map() {
        let tags = ItemTags::default();
        let map = ItemStack::new(ItemKind::FilledMap, 1);
        let state = |maps: &MapStore, additional| map_state(&map, maps.get(1), additional, &tags);
        let paper = Some(ItemKind::Paper);
        assert_eq!(state(&stored_map(0, false), paper), (false, 0));
        assert_eq!(state(&stored_map(4, false), paper), (true, 1));
        assert_eq!(state(&stored_map(4, true), paper), (true, 2));
        assert_eq!(
            state(&stored_map(0, true), Some(ItemKind::GlassPane)),
            (true, 1)
        );
        assert_eq!(state(&stored_map(0, true), Some(ItemKind::Map)), (true, 0));
        assert_eq!(map_state(&map, None, paper, &tags), (false, 0));
    }
}
