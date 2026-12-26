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
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use crate::lang;
use crate::net::registry_holder::RegistryHolder;
use crate::player::menu_click::{ContainerKind, LOOM_RESULT_SLOT};
use crate::renderer::pipelines::entity_renderer::dye_color_tint;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::block::model::TextureId;
use crate::world::block::render_assets::banner_item_color;
use crate::world::block_entity::{BANNER_PATTERN_REGISTRY, banner_pattern_assets};

const NO_ITEM_REQUIRED: &str = "minecraft:no_item_required";
/// `data/minecraft/tags/banner_pattern/no_item_required.json`, for servers
/// before 1.20.5, which sync no pattern registry to read their tags by.
const NO_ITEM_REQUIRED_PATTERNS: [&str; 32] = [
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
    "gradient",
    "gradient_up",
];
/// `BannerPatternLayers` a banner takes from a loom.
const MAX_PATTERNS: usize = 6;
const COLUMNS: usize = 4;
const ROWS: usize = 4;
/// The top left of the pattern buttons.
const PATTERNS_ORIGIN: (f32, f32) = (60.0, 13.0);
const PATTERN_SIZE: f32 = 14.0;
const SCROLLER: [f32; 4] = [119.0, 13.0, 12.0, 15.0];
const SCROLLER_TRACK: [f32; 4] = [119.0, 13.0, 12.0, 56.0];
/// Where `mouseClicked` takes hold of the scroller.
const SCROLL_GRAB: [f32; 4] = [119.0, 9.0, 12.0, 56.0];
const SCROLL_HEIGHT: f32 = 56.0;
/// The banner preview, the flag's front face.
const PREVIEW: [f32; 4] = [141.0, 8.0, 20.0, 40.0];
/// The slots' positions (`LoomMenu`'s banner, dye, pattern and result).
const SLOTS: [(f32, f32); 4] = [(13.0, 26.0), (33.0, 26.0), (23.0, 45.0), (143.0, 57.0)];
const EMPTY_SLOTS: [Option<SpriteId>; 4] = [
    Some(SpriteId::LoomBannerSlot),
    Some(SpriteId::LoomDyeSlot),
    Some(SpriteId::LoomPatternSlot),
    None,
];

/// What the server says about banner patterns.
#[derive(Clone, Copy)]
pub struct PatternSource<'a> {
    pub registries: &'a RegistryHolder,
    /// The `minecraft:banner_pattern` tags, by the registry's ids.
    pub tags: &'a HashMap<String, Vec<usize>>,
}

/// A pattern the loom offers.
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
        Some(Self {
            holder: Holder::Reference(BannerPatternKind::new_raw(index as u32)),
            asset: Identifier::new(name),
            translation_key: format!("block.minecraft.banner.{name}"),
        })
    }
}

fn pattern_sprite(asset: &Identifier) -> SpriteId {
    SpriteId::BannerPattern(TextureId::intern(&asset.to_string()))
}

fn vanilla_index(name: &str) -> Option<usize> {
    BannerPatternKindKey::ALL
        .iter()
        .position(|key| key.clone().into_ident().path() == name)
}

/// The patterns of the vanilla tag `key`.
fn vanilla_tag(key: &Identifier) -> Vec<LoomPattern> {
    let names: &[&str] = match key.path() {
        "no_item_required" => &NO_ITEM_REQUIRED_PATTERNS,
        "pattern_item/bordure_indented" => &["curly_border"],
        "pattern_item/field_masoned" => &["bricks"],
        path => match path.strip_prefix("pattern_item/") {
            Some(name) => return LoomPattern::vanilla(name).into_iter().collect(),
            None => &[],
        },
    };
    names
        .iter()
        .filter_map(|name| LoomPattern::vanilla(name))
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
                asset: Identifier::new(
                    nbt.string("asset_id")
                        .map(|asset| asset.to_string())
                        .unwrap_or_default(),
                ),
                translation_key: nbt
                    .string("translation_key")
                    .map(|key| key.to_string())
                    .unwrap_or_default(),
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

fn dye_of(stack: &ItemStack) -> DyeColor {
    stack
        .component::<Dye>()
        .map_or(DyeColor::White, |dye| dye.color)
}

/// What the screen and the menu keep between frames.
#[derive(Default)]
pub struct LoomState {
    /// `LoomMenu.selectablePatterns`.
    selectable: Vec<LoomPattern>,
    /// `LoomScreen.displayPatterns`.
    display: bool,
    scroll_offs: f32,
    start_row: usize,
    scrolling: bool,
    /// The banner, dye and pattern stacks the screen last saw.
    seen: [ItemStack; 3],
    /// Each pattern's `asset_id`, by protocol id, for the preview's layers.
    assets: Vec<Identifier>,
}

impl LoomState {
    fn total_rows(&self) -> usize {
        self.selectable.len().div_ceil(COLUMNS)
    }

    fn offscreen_rows(&self) -> usize {
        self.total_rows().saturating_sub(ROWS)
    }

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
        };
        *selected = chosen.map_or(-1, |index| index as i16);
        match chosen {
            Some(index) if banner_layers(&slots[0]).len() < MAX_PATTERNS => {
                self.set_up_result(index, slots);
            }
            Some(_) => {
                *selected = -1;
                slots[LOOM_RESULT_SLOT] = ItemStack::Empty;
            }
            None => slots[LOOM_RESULT_SLOT] = ItemStack::Empty,
        }
    }

    /// `LoomMenu.setupResultSlot`.
    fn set_up_result(&self, pattern: usize, slots: &mut [ItemStack]) {
        let (Some(banner), false) = (slots[0].as_present(), slots[1].is_empty()) else {
            slots[LOOM_RESULT_SLOT] = ItemStack::Empty;
            return;
        };
        let mut layers = banner_layers(&slots[0]);
        layers.push(BannerPatternLayer {
            pattern: self.selectable[pattern].holder.clone(),
            color: dye_of(&slots[1]),
        });
        let mut one = banner.clone();
        one.count = 1;
        slots[LOOM_RESULT_SLOT] = ItemStack::Present(one.with(&BannerPatterns { layers }));
    }

    /// `LoomMenu.clickMenuButton`.
    fn click_menu_button(&self, index: usize, slots: &mut [ItemStack], selected: &mut i16) -> bool {
        if index >= self.selectable.len() {
            return false;
        }
        *selected = index as i16;
        self.set_up_result(index, slots);
        true
    }

    fn container_changed(&mut self, slots: &[ItemStack]) {
        let inputs = [&slots[0], &slots[1], &slots[2]];
        if inputs != self.seen.each_ref() {
            self.display = !inputs[0].is_empty()
                && !inputs[1].is_empty()
                && banner_layers(inputs[0]).len() < MAX_PATTERNS
                && !self.selectable.is_empty();
            self.seen = inputs.map(ItemStack::clone);
        }
        if self.start_row >= self.total_rows() {
            self.start_row = 0;
            self.scroll_offs = 0.0;
        }
    }

    fn scrolled_to(&mut self, scroll_offs: f32) {
        self.scroll_offs = scroll_offs.clamp(0.0, 1.0);
        self.start_row = (self.scroll_offs * self.offscreen_rows() as f32 + 0.5) as usize;
    }
}

/// The GUI-unit `[x, y, w, h]` of the pattern button `pos` places from the
/// first shown.
fn pattern_cell(pos: usize) -> [f32; 4] {
    [
        PATTERNS_ORIGIN.0 + (pos % COLUMNS) as f32 * PATTERN_SIZE,
        PATTERNS_ORIGIN.1 + (pos / COLUMNS) as f32 * PATTERN_SIZE,
        PATTERN_SIZE,
        PATTERN_SIZE,
    ]
}

/// The part of a banner texture from `u` to 21 and 1 to 41 of 64, drawn over
/// `rect`.
fn push_flag(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    [x, y, w, h]: [f32; 4],
    sprite: SpriteId,
    u: f32,
    tint: [f32; 4],
) {
    let [x, y, w, h] = panel.rect([x, y, w, h]);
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
    let Some(base) = result.as_present().and_then(banner_item_color) else {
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
    let layers = banner_layers(result);
    let layers =
        std::iter::once((Identifier::new("base"), base)).chain(layers.iter().filter_map(|layer| {
            let asset = match &layer.pattern {
                Holder::Reference(entry) => assets.get(entry.protocol_id() as usize)?,
                Holder::Direct(direct) => &direct.asset_id,
            };
            Some((asset.clone(), layer.color))
        }));
    for (asset, color) in layers {
        push_flag(
            elements,
            panel,
            PREVIEW,
            pattern_sprite(&asset),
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

    let active = state.display && state.offscreen_rows() > 0;

    // `mouseDragged` and `mouseScrolled`.
    if active {
        if state.scrolling && input.cursor_moved {
            let top = panel.oy + SCROLLER[1] * panel.scale;
            let height = SCROLL_HEIGHT * panel.scale;
            let grip = SCROLLER[3] * panel.scale;
            state.scrolled_to((cursor.1 - top - grip / 2.0) / (height - grip));
        }
        if scroll != 0.0 {
            let rows = state.offscreen_rows() as f32;
            state.scrolled_to(state.scroll_offs - scroll / rows);
        }
    }

    // `mouseClicked`, for any mouse button: a picked pattern consumes the
    // click.
    let mut button = None;
    let first = state.start_row * COLUMNS;
    if state.display && (input.left_pressed || input.right_pressed || input.mouse_pressed) {
        button = (0..COLUMNS * ROWS)
            .find(|&pos| {
                panel.holds(cursor, pattern_cell(pos))
                    && state.click_menu_button(first + pos, slots, &mut data[0])
            })
            .map(|pos| (first + pos) as u32);
        if button.is_some() {
            state.container_changed(slots);
        } else if panel.holds(cursor, SCROLL_GRAB) {
            state.scrolling = true;
        }
    }
    if input.mouse_released {
        state.scrolling = false;
    }

    let has_max = banner_layers(&slots[0]).len() >= MAX_PATTERNS;
    if has_max {
        let (x, y) = SLOTS[LOOM_RESULT_SLOT];
        panel.image(elements, SpriteId::LoomError, x - 5.0, y - 5.0, 26.0, 26.0);
    } else {
        push_preview(elements, &panel, &slots[LOOM_RESULT_SLOT], &state.assets);
    }

    // TODO: the resize and not-allowed cursors over the scroller.
    let [scroller_x, scroller_y, scroller_w, scroller_h] = SCROLLER;
    panel.image(
        elements,
        if active {
            SpriteId::LoomScroller
        } else {
            SpriteId::LoomScrollerDisabled
        },
        scroller_x,
        scroller_y + (41.0 * state.scroll_offs).trunc(),
        scroller_w,
        scroller_h,
    );

    let selected = usize::try_from(data[0]).ok();
    let mut tooltip = None;
    if state.display {
        let first = state.start_row * COLUMNS;
        let shown = state.selectable.iter().enumerate().skip(first);
        for (index, pattern) in shown.take(COLUMNS * ROWS) {
            let cell = pattern_cell(index - first);
            let [x, y, w, h] = cell;
            let sprite = if selected == Some(index) {
                SpriteId::LoomPatternSelected
            } else if panel.holds(cursor, cell) {
                tooltip = Some(format!(
                    "{}.{}",
                    pattern.translation_key,
                    dye_of(&slots[1]).name()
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

    let pointer = tooltip.is_some() || (active && panel.holds(cursor, SCROLLER_TRACK));
    if let Some(key) = tooltip {
        let text = lang::translate(&key).unwrap_or(&key);
        push_tooltip(elements, cursor, screen_w, screen_h, gs, text);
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
        assert_eq!((state.display, state.offscreen_rows()), (true, 4));
        assert_eq!((selected, &slots[3]), (-1, &ItemStack::Empty));
    }

    /// The only pattern of a pattern item is picked, and its layer goes on a
    /// single banner in the dye's colour.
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
        assert!(!state.click_menu_button(99, &mut slots, &mut selected));
        assert!(state.click_menu_button(5, &mut slots, &mut selected));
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
        state.click_menu_button(0, &mut slots, &mut selected);
        let layer = banner_layers(&slots[3]).remove(0);
        let layers = vec![layer; MAX_PATTERNS];
        slots[0] = slots[0].clone().with(&BannerPatterns { layers });
        set_all(&mut state, &mut slots, &mut selected);
        assert_eq!((selected, &slots[3]), (-1, &ItemStack::Empty));
        assert!(!state.display);
    }
}
