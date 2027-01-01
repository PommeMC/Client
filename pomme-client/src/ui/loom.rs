//! The loom screen (vanilla `LoomScreen` + `LoomMenu`): the banner, dye and
//! pattern item slots 0-2, result slot 3, player inventory 4..31, hotbar
//! 31..40. The server's selected pattern arrives as menu data value 0.

use std::collections::HashMap;
use std::time::Instant;

use pomme_item::ItemStack;
use pomme_item::components::{
    BannerPatternLayer, BannerPatterns, DirectBannerPattern, Dye, DyeColor, ProvidesBannerPatterns,
};
use pomme_registry::data::{BannerPatternKind, BannerPatternKindKey};
use pomme_registry::{DataRegistry, DataRegistryKey, Holder, HolderSet, Identifier};

use super::common::push_tooltip;
use super::container::{
    ContainerInput, ContainerResult, DragState, GridScroll, Panel, ScrollGrid, SlotCtx,
    gesture_result, push_cursor_stack, push_panel,
};
use crate::net::registry_holder::RegistryHolder;
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::{ContainerKind, LOOM_RESULT_SLOT};
use crate::renderer::pipelines::block_entity::BANNER_PATTERN_BASE;
use crate::renderer::pipelines::entity_renderer::dye_color_tint;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::block::model::TextureId;
use crate::world::block_entity::{
    BANNER_PATTERN_REGISTRY, banner_layer_asset, banner_layer_description, banner_pattern_asset,
    banner_pattern_assets, banner_pattern_entry_key, banner_pattern_translation_key,
};

const NO_ITEM_REQUIRED: &str = "minecraft:no_item_required";
/// 1.20.1's `BannerPatternTags.NO_ITEM_REQUIRED`, for servers before 1.20.5,
/// which sync no pattern registry to read their tags by. The server takes a
/// pick by its place in this list, which later versions reordered.
const NO_ITEM_REQUIRED_PATTERNS: [&str; 34] = [
    "square_bottom_left",
    "square_bottom_right",
    "square_top_left",
    "square_top_right",
    "stripe_bottom",
    "stripe_top",
    "stripe_left",
    "stripe_right",
    "stripe_center",
    "stripe_middle",
    "stripe_downright",
    "stripe_downleft",
    "small_stripes",
    "cross",
    "straight_cross",
    "triangle_bottom",
    "triangle_top",
    "triangles_bottom",
    "triangles_top",
    "diagonal_left",
    "diagonal_up_right",
    "diagonal_up_left",
    "diagonal_right",
    "circle",
    "rhombus",
    "half_vertical",
    "half_horizontal",
    "half_vertical_right",
    "half_horizontal_bottom",
    "border",
    "curly_border",
    "gradient",
    "gradient_up",
    "bricks",
];
/// `BannerPatternLayers` a banner takes from a loom.
const MAX_PATTERNS: usize = 6;
const PATTERNS: ScrollGrid = ScrollGrid {
    origin: (60.0, 13.0),
    cell: (14.0, 14.0),
    rows: 4,
    scroller_y: 13.0,
    track_height: 56.0,
};
const PREVIEW: [f32; 4] = [141.0, 8.0, 20.0, 40.0];
/// The slots' positions (`LoomMenu`'s banner, dye, pattern and result).
const SLOTS: [(f32, f32); 4] = [(13.0, 26.0), (33.0, 26.0), (23.0, 45.0), (143.0, 57.0)];
const EMPTY_SLOTS: [Option<SpriteId>; 4] = [
    Some(SpriteId::LoomBannerSlot),
    Some(SpriteId::LoomDyeSlot),
    Some(SpriteId::LoomPatternSlot),
    None,
];

#[derive(Clone, Copy)]
pub struct PatternSource<'a> {
    pub registries: &'a RegistryHolder,
    pub tags: &'a HashMap<String, Vec<usize>>,
}

#[derive(Clone, Debug, PartialEq)]
struct LoomPattern {
    holder: Holder<BannerPatternKind, DirectBannerPattern>,
    asset: Identifier,
    translation_key: String,
}

impl LoomPattern {
    /// The vanilla pattern `name`, for a server that syncs no registry.
    fn vanilla(name: &str) -> Option<Self> {
        let index = vanilla_index(name)?;
        let asset = Identifier::new(name);
        Some(Self {
            holder: Holder::Reference(BannerPatternKind::new_raw(index as u32)),
            translation_key: banner_pattern_translation_key(&asset),
            asset,
        })
    }
}

fn pattern_sprite(asset: &Identifier) -> SpriteId {
    TextureId::get(&asset.to_string()).map_or(SpriteId::Missing, SpriteId::BannerPattern)
}

fn vanilla_index(name: &str) -> Option<usize> {
    BannerPatternKindKey::ALL
        .iter()
        .position(|key| key.clone().into_ident().path() == name)
}

fn vanilla_tag(key: &Identifier) -> Vec<LoomPattern> {
    if key.path() == "no_item_required" {
        return NO_ITEM_REQUIRED_PATTERNS
            .into_iter()
            .filter_map(LoomPattern::vanilla)
            .collect();
    }
    let item_pattern = key.path().strip_prefix("pattern_item/");
    item_pattern
        .and_then(LoomPattern::vanilla)
        .into_iter()
        .collect()
}

/// `LoomMenu.getSelectablePatterns`: the pattern item's, or with none the
/// ones needing no item.
fn selectable_patterns(pattern_item: &ItemStack, source: PatternSource) -> Vec<LoomPattern> {
    let set = if pattern_item.is_empty() {
        HolderSet::Named {
            key: Identifier::new(NO_ITEM_REQUIRED),
            contents: Vec::new(),
        }
    } else {
        match pattern_item.component::<ProvidesBannerPatterns>() {
            Some(provides) => provides.patterns,
            None => return Vec::new(),
        }
    };
    let registry_id = Identifier::new(BANNER_PATTERN_REGISTRY);
    let Some(registry) = source.registries.get(&registry_id) else {
        return match set {
            HolderSet::Named { key, .. } => vanilla_tag(&key),
            HolderSet::Direct { contents } => contents
                .iter()
                .filter_map(|kind| BannerPatternKindKey::ALL.get(kind.protocol_id() as usize))
                .filter_map(|key| LoomPattern::vanilla(key.clone().into_ident().path()))
                .collect(),
        };
    };
    let ids: Vec<usize> = match set {
        HolderSet::Named { key, .. } => source
            .tags
            .get(&key.to_string())
            .cloned()
            .unwrap_or_default(),
        HolderSet::Direct { contents } => contents
            .iter()
            .map(|kind| kind.protocol_id() as usize)
            .collect(),
    };
    ids.into_iter()
        .filter_map(|id| {
            let (_, nbt) = registry.map.get_index(id)?;
            Some(LoomPattern {
                holder: Holder::Reference(BannerPatternKind::new_raw(id as u32)),
                asset: banner_pattern_asset(nbt),
                translation_key: banner_pattern_entry_key(nbt).unwrap_or_default(),
            })
        })
        .collect()
}

fn banner_layers(stack: &ItemStack) -> Vec<BannerPatternLayer> {
    stack
        .component::<BannerPatterns>()
        .unwrap_or_default()
        .layers
}

fn is_full(banner: &ItemStack) -> bool {
    banner_layers(banner).len() >= MAX_PATTERNS
}

/// `BannerItem.getColor`.
fn banner_color(stack: &ItemStack) -> Option<DyeColor> {
    let name = item_resource_name(stack.as_present()?.kind);
    DyeColor::from_name(name.strip_suffix("_banner")?)
}

fn dye_of(stack: &ItemStack) -> DyeColor {
    stack
        .component::<Dye>()
        .map_or(DyeColor::White, |dye| dye.color)
}

#[derive(Default)]
pub struct LoomState {
    /// `LoomMenu.selectablePatterns`.
    selectable: Vec<LoomPattern>,
    /// `LoomScreen.displayPatterns`.
    display: bool,
    scroll: GridScroll,
    /// The banner, dye and pattern stacks the screen last saw.
    seen: [ItemStack; 3],
    /// Each pattern's `asset_id`, by protocol id, for the preview's layers.
    assets: Vec<Identifier>,
}

impl LoomState {
    /// Slot `index` just set, as its listeners run: `LoomMenu.slotsChanged`
    /// for an input, then `LoomScreen.containerChanged`.
    pub fn slot_set(
        &mut self,
        index: usize,
        slots: &mut [ItemStack],
        selected: &mut i16,
        source: PatternSource,
    ) {
        if index < LOOM_RESULT_SLOT {
            self.assets = banner_pattern_assets(source.registries);
            self.slots_changed(slots, selected, source);
        }
        if index <= LOOM_RESULT_SLOT {
            self.container_changed(slots);
        }
    }

    fn slots_changed(
        &mut self,
        slots: &mut [ItemStack],
        selected: &mut i16,
        source: PatternSource,
    ) {
        let [banner, dye, pattern_item] = [&slots[0], &slots[1], &slots[2]];
        if banner.is_empty() || dye.is_empty() {
            slots[LOOM_RESULT_SLOT] = ItemStack::Empty;
            self.selectable.clear();
            *selected = -1;
            return;
        }
        let previous = std::mem::replace(
            &mut self.selectable,
            selectable_patterns(pattern_item, source),
        );
        let kept = usize::try_from(*selected)
            .ok()
            .and_then(|index| previous.get(index));
        let chosen = if self.selectable.len() == 1 {
            Some(0)
        } else {
            kept.and_then(|kept| self.selectable.iter().position(|p| p == kept))
        }
        .filter(|_| !is_full(&slots[0]));
        *selected = chosen.map_or(-1, |index| index as i16);
        match chosen {
            Some(index) => set_up_result(&self.selectable[index], slots),
            None => slots[LOOM_RESULT_SLOT] = ItemStack::Empty,
        }
    }

    fn container_changed(&mut self, slots: &[ItemStack]) {
        let inputs = [&slots[0], &slots[1], &slots[2]];
        if inputs != self.seen.each_ref() {
            self.display = !inputs[0].is_empty()
                && !inputs[1].is_empty()
                && !is_full(inputs[0])
                && !self.selectable.is_empty();
            self.seen = inputs.map(ItemStack::clone);
        }
        if self.scroll.first() >= self.selectable.len() {
            self.scroll.reset();
        }
    }
}

/// `LoomMenu.setupResultSlot`.
fn set_up_result(pattern: &LoomPattern, slots: &mut [ItemStack]) {
    let (Some(banner), false) = (slots[0].as_present(), slots[1].is_empty()) else {
        slots[LOOM_RESULT_SLOT] = ItemStack::Empty;
        return;
    };
    let mut layers = banner_layers(&slots[0]);
    layers.push(BannerPatternLayer {
        pattern: pattern.holder.clone(),
        color: dye_of(&slots[1]),
    });
    let mut one = banner.clone();
    one.count = 1;
    slots[LOOM_RESULT_SLOT] = ItemStack::Present(one.with(&BannerPatterns { layers }));
}

/// `LoomMenu.clickMenuButton`.
fn click_menu_button(
    selectable: &[LoomPattern],
    index: usize,
    slots: &mut [ItemStack],
    selected: &mut i16,
) -> bool {
    let Some(pattern) = selectable.get(index) else {
        return false;
    };
    *selected = index as i16;
    set_up_result(pattern, slots);
    true
}

/// The part of a banner texture from `u` to 21 and 1 to 41 of 64, drawn over
/// `rect`.
fn push_flag(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    rect: [f32; 4],
    sprite: SpriteId,
    u: f32,
    tint: [f32; 4],
) {
    let [x, y, w, h] = panel.rect(rect);
    elements.push(MenuElement::SubImage {
        x,
        y,
        w,
        h,
        sprite,
        src_rect: [u / 64.0, 1.0 / 64.0, 21.0 / 64.0, 41.0 / 64.0],
        tint,
    });
}

/// `GuiBannerResultRenderer`: the flag in its base colour under the result's
/// layers.
fn push_preview(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    result: &ItemStack,
    assets: &[Identifier],
) {
    let Some(base) = banner_color(result) else {
        return;
    };
    let tint = |color: DyeColor| dye_color_tint(color.id() as u8);
    push_flag(
        elements,
        panel,
        PREVIEW,
        SpriteId::BannerFlag,
        1.0,
        [1.0; 4],
    );
    let pattern_layers = banner_layers(result);
    let base_asset = Identifier::new(BANNER_PATTERN_BASE);
    let layers = std::iter::once((&base_asset, base)).chain(
        pattern_layers
            .iter()
            .filter_map(|layer| Some((banner_layer_asset(&layer.pattern, assets)?, layer.color))),
    );
    for (asset, color) in layers {
        push_flag(
            elements,
            panel,
            PREVIEW,
            pattern_sprite(asset),
            1.0,
            tint(color),
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_loom(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    scroll: f32,
    slots: &mut [ItemStack],
    data: &mut [i16],
    title: &str,
    state: &mut LoomState,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
) -> ContainerResult {
    let kind = ContainerKind::Loom;
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::LoomBackground,
    );
    panel.label(elements, 8.0, 4.0, title);
    panel.inventory_label(elements, 72.0);

    let count = if state.display {
        state.selectable.len()
    } else {
        0
    };
    let button = state
        .scroll
        .update(&PATTERNS, &panel, cursor, input, scroll, count, |index| {
            click_menu_button(&state.selectable, index, slots, &mut data[0])
        });
    if button.is_some() {
        state.container_changed(slots);
    }

    if is_full(&slots[0]) {
        let (x, y) = SLOTS[LOOM_RESULT_SLOT];
        panel.image(elements, SpriteId::LoomError, x - 5.0, y - 5.0, 26.0, 26.0);
    } else {
        push_preview(elements, &panel, &slots[LOOM_RESULT_SLOT], &state.assets);
    }

    // TODO: the resize and not-allowed cursors over the scroller.
    state.scroll.push_scroller(
        elements,
        &PATTERNS,
        &panel,
        count,
        [SpriteId::LoomScroller, SpriteId::LoomScrollerDisabled],
    );

    let selected = usize::try_from(data[0]).ok();
    let mut tooltip = None;
    if state.display {
        let first = state.scroll.first();
        let shown = state.selectable.iter().enumerate().skip(first);
        for (index, pattern) in shown.take(PATTERNS.shown()) {
            let cell = PATTERNS.cell(index - first);
            let [x, y, w, h] = cell;
            let sprite = if selected == Some(index) {
                SpriteId::LoomPatternSelected
            } else if panel.holds(cursor, cell) {
                tooltip = Some(banner_layer_description(
                    &pattern.translation_key,
                    dye_of(&slots[1]).name(),
                ));
                SpriteId::LoomPatternHighlighted
            } else {
                SpriteId::LoomPattern
            };
            panel.image(elements, sprite, x, y, w, h);
            let banner = [x + 4.0, y + 2.0, 5.0, 10.0];
            let [rx, ry, rw, rh] = panel.rect(banner);
            elements.push(MenuElement::Rect {
                x: rx,
                y: ry,
                w: rw,
                h: rh,
                corner_radius: 0.0,
                color: dye_color_tint(DyeColor::Gray.id() as u8),
            });
            let sprite = pattern_sprite(&pattern.asset);
            push_flag(elements, &panel, banner, sprite, 0.0, [1.0; 4]);
        }
    }

    let slots = &*slots;
    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 4, 31, 84.0);
    for (num, (&(x, y), empty)) in SLOTS.iter().zip(EMPTY_SLOTS).enumerate() {
        ctx.slot(x, y, &slots[num], empty, num as u16);
    }
    let (hovered, shown_cursor) = ctx.finish(cursor_item);

    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

    let pointer = tooltip.is_some()
        || (PATTERNS.offscreen_rows(count) > 0 && PATTERNS.track_holds(&panel, cursor));
    if let Some(text) = tooltip {
        push_tooltip(elements, cursor, screen_w, screen_h, gs, &text);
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
    use pomme_item::components::ItemModel;
    use pomme_registry::builtin::ItemKind;

    use super::*;

    fn stack(kind: ItemKind, count: i32) -> ItemStack {
        ItemStack::new(kind, count)
    }

    fn set_all(state: &mut LoomState, slots: &mut [ItemStack], selected: &mut i16) {
        let registries = RegistryHolder::default();
        let tags = HashMap::new();
        let source = PatternSource {
            registries: &registries,
            tags: &tags,
        };
        for index in 0..3 {
            state.slot_set(index, slots, selected, source);
        }
    }

    fn loom(pattern_item: ItemStack) -> (LoomState, Vec<ItemStack>, i16) {
        let mut state = LoomState::default();
        let mut slots = vec![
            stack(ItemKind::WhiteBanner, 4),
            stack(ItemKind::RedDye, 4),
            pattern_item,
            ItemStack::Empty,
        ];
        let mut selected = -1;
        set_all(&mut state, &mut slots, &mut selected);
        (state, slots, selected)
    }

    #[test]
    fn a_banner_and_dye_offer_the_patterns_needing_no_item() {
        let (state, slots, selected) = loom(ItemStack::Empty);
        assert_eq!(state.selectable.len(), NO_ITEM_REQUIRED_PATTERNS.len());
        assert!(state.display);
        assert_eq!(PATTERNS.offscreen_rows(state.selectable.len()), 5);
        assert_eq!((selected, &slots[3]), (-1, &ItemStack::Empty));
        // The server takes a pick by its place in the list.
        let names: Vec<_> = state.selectable[29..]
            .iter()
            .map(|p| p.asset.path())
            .collect();
        assert_eq!(
            names,
            [
                "border",
                "curly_border",
                "gradient",
                "gradient_up",
                "bricks"
            ]
        );
    }

    #[test]
    fn the_preview_takes_the_items_colour() {
        let custom = stack(ItemKind::RedBanner, 1).with(&ItemModel {
            id: Identifier::new("pack:flag"),
        });
        assert_eq!(banner_color(&custom), Some(DyeColor::Red));
        assert_eq!(banner_color(&stack(ItemKind::RedDye, 1)), None);
    }

    #[test]
    fn a_pattern_item_picks_its_one_pattern() {
        let (state, slots, selected) = loom(stack(ItemKind::CreeperBannerPattern, 1));
        assert_eq!((state.selectable.len(), selected), (1, 0));
        assert_eq!(slots[3].as_present().map(|banner| banner.count), Some(1));
        let layers = banner_layers(&slots[3]);
        assert_eq!(layers.len(), 1);
        assert_eq!(layers[0].color, DyeColor::Red);
    }

    #[test]
    fn picking_a_pattern_keeps_it_as_the_inputs_change() {
        let (mut state, mut slots, mut selected) = loom(ItemStack::Empty);
        let mut click =
            |index| click_menu_button(&state.selectable, index, &mut slots, &mut selected);
        assert!(!click(99));
        assert!(click(5));
        assert_eq!(banner_layers(&slots[3]).len(), 1);
        slots[1] = stack(ItemKind::BlueDye, 1);
        set_all(&mut state, &mut slots, &mut selected);
        assert_eq!(selected, 5);
        assert_eq!(banner_layers(&slots[3])[0].color, DyeColor::Blue);
        slots[1] = ItemStack::Empty;
        set_all(&mut state, &mut slots, &mut selected);
        assert_eq!((selected, &slots[3]), (-1, &ItemStack::Empty));
        assert!(!state.display);
    }

    #[test]
    fn a_full_banner_takes_no_more_patterns() {
        let (mut state, mut slots, mut selected) = loom(ItemStack::Empty);
        click_menu_button(&state.selectable, 0, &mut slots, &mut selected);
        let layer = banner_layers(&slots[3]).remove(0);
        let layers = vec![layer; MAX_PATTERNS];
        slots[0] = slots[0].clone().with(&BannerPatterns { layers });
        set_all(&mut state, &mut slots, &mut selected);
        assert_eq!((selected, &slots[3]), (-1, &ItemStack::Empty));
        assert!(!state.display);
    }
}
