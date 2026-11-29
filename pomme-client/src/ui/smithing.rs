//! The smithing screen (vanilla `SmithingScreen` + `SmithingMenu`): the
//! template, base and addition slots 0-2, result 3, player inventory 4..30,
//! hotbar 31..39. A recipe the inputs don't make arrives as menu data value
//! 0 (`hasRecipeError`).

use std::time::Instant;

use pomme_item::ItemStack;
use pomme_registry::builtin::ItemKind;

use super::common::{FONT_SIZE, WHITE, push_tooltip_lines};
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, gesture_result, push_cursor_stack,
    push_panel,
};
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};

/// `SmithingScreen`'s error icon, `[x, y, w, h]`.
const ERROR_ICON: [f32; 4] = [65.0, 46.0, 28.0, 21.0];
/// The input slots' positions (`SmithingMenu`'s `*_X_PLACEMENT` at
/// `SLOT_Y_PLACEMENT`), then the result's.
const SLOTS: [(f32, f32); 4] = [(8.0, 48.0), (26.0, 48.0), (44.0, 48.0), (98.0, 48.0)];
/// `SmithingScreen.TOOLTIP_WIDTH`.
const TOOLTIP_WIDTH: f32 = 115.0;

/// `SmithingScreen.EMPTY_SLOT_SMITHING_TEMPLATES`.
const TEMPLATE_ICONS: &[SpriteId] = &[
    SpriteId::EmptySmithingTemplateArmorTrim,
    SpriteId::EmptySmithingTemplateNetheriteUpgrade,
];

/// A `SmithingTemplateItem`'s hints for the other two slots: the icons
/// cycled in each while empty, and their tooltips' translation keys.
struct Template {
    base_icons: &'static [SpriteId],
    addition_icons: &'static [SpriteId],
    base_description: &'static str,
    addition_description: &'static str,
}

/// `SmithingTemplateItem.createArmorTrimTemplate`.
const ARMOR_TRIM: Template = Template {
    base_icons: &[
        SpriteId::EmptyHelmet,
        SpriteId::EmptyChestplate,
        SpriteId::EmptyLeggings,
        SpriteId::EmptyBoots,
    ],
    addition_icons: &[
        SpriteId::EmptyIngot,
        SpriteId::EmptyRedstoneDust,
        SpriteId::EmptyLapisLazuli,
        SpriteId::EmptyQuartz,
        SpriteId::EmptyDiamond,
        SpriteId::EmptyEmerald,
        SpriteId::EmptyAmethystShard,
    ],
    base_description: "item.minecraft.smithing_template.armor_trim.base_slot_description",
    addition_description: "item.minecraft.smithing_template.armor_trim.additions_slot_description",
};

/// `SmithingTemplateItem.createNetheriteUpgradeTemplate`.
const NETHERITE_UPGRADE: Template = Template {
    base_icons: &[
        SpriteId::EmptyHelmet,
        SpriteId::EmptySword,
        SpriteId::EmptyChestplate,
        SpriteId::EmptyPickaxe,
        SpriteId::EmptyLeggings,
        SpriteId::EmptyAxe,
        SpriteId::EmptyBoots,
        SpriteId::EmptyHoe,
        SpriteId::EmptyShovel,
        SpriteId::EmptyNautilusArmor,
        SpriteId::EmptySpear,
    ],
    addition_icons: &[SpriteId::EmptyIngot],
    base_description: "item.minecraft.smithing_template.netherite_upgrade.base_slot_description",
    addition_description: "item.minecraft.smithing_template.netherite_upgrade.additions_slot_description",
};

/// `SmithingScreen.getTemplateItem`: the template in slot 0, if it's one.
fn template_in(slots: &[ItemStack]) -> Option<&'static Template> {
    let kind = slots.first()?.as_present()?.kind;
    if kind == ItemKind::NetheriteUpgradeSmithingTemplate {
        Some(&NETHERITE_UPGRADE)
    } else {
        crate::player::inventory::item_resource_name(kind)
            .ends_with("_armor_trim_smithing_template")
            .then_some(&ARMOR_TRIM)
    }
}

/// Vanilla `CyclingSlotBackground`: an empty slot's hint icons, each shown
/// for 30 ticks and faded in over 4.
#[derive(Default)]
struct CyclingIcons {
    icons: &'static [SpriteId],
    tick: u32,
    index: usize,
}

impl CyclingIcons {
    fn tick(&mut self, icons: &'static [SpriteId]) {
        if self.icons != icons {
            self.icons = icons;
            self.index = 0;
        }
        if !self.icons.is_empty() {
            self.tick += 1;
            if self.tick.is_multiple_of(30) {
                self.index = (self.index + 1) % self.icons.len();
            }
        }
    }

    fn draw(
        &self,
        elements: &mut Vec<MenuElement>,
        panel: &Panel,
        (x, y): (f32, f32),
        filled: bool,
        partial_tick: f32,
    ) {
        if self.icons.is_empty() || filled {
            return;
        }
        let alpha = if self.icons.len() > 1 && self.tick >= 30 {
            ((self.tick % 30) as f32 + partial_tick).min(4.0) / 4.0
        } else {
            1.0
        };
        let rect = [x, y, 16.0, 16.0];
        if alpha < 1.0 {
            let previous = (self.index + self.icons.len() - 1) % self.icons.len();
            panel.faded_image(elements, self.icons[previous], rect, 1.0 - alpha);
        }
        panel.faded_image(elements, self.icons[self.index], rect, alpha);
    }
}

/// The screen's own state (vanilla `SmithingScreen`'s cycling icons), kept
/// on the open container.
#[derive(Default)]
pub struct SmithingState {
    icons: [CyclingIcons; 3],
}

impl SmithingState {
    /// `SmithingScreen.containerTick`.
    pub fn tick(&mut self, slots: &[ItemStack]) {
        let template = template_in(slots);
        let [template_icons, base, addition] = &mut self.icons;
        template_icons.tick(TEMPLATE_ICONS);
        base.tick(template.map_or(&[], |t| t.base_icons));
        addition.tick(template.map_or(&[], |t| t.addition_icons));
    }
}

#[allow(clippy::too_many_arguments)]
pub fn build_smithing(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    kind: ContainerKind,
    slots: &[ItemStack],
    data: &[i16],
    title: &str,
    state: &SmithingState,
    partial_tick: f32,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
    text_width_fn: &dyn Fn(&str, f32) -> f32,
) -> ContainerResult {
    let panel = push_panel(
        elements,
        screen_w,
        screen_h,
        gs,
        166.0,
        SpriteId::SmithingBackground,
    );
    panel.label(elements, 44.0, 15.0, title);
    panel.inventory_label(elements, 72.0);

    let item = |num: usize| slots.get(num).unwrap_or(&ItemStack::Empty);
    for (num, icons) in state.icons.iter().enumerate() {
        icons.draw(
            elements,
            &panel,
            SLOTS[num],
            item(num).is_present(),
            partial_tick,
        );
    }
    let has_recipe_error = data[0] > 0;
    if has_recipe_error {
        let [x, y, w, h] = ERROR_ICON;
        panel.image(elements, SpriteId::SmithingError, x, y, w, h);
    }

    let mut ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    ctx.player_rows(slots, 4, 31, 84.0);
    for (num, &(x, y)) in SLOTS.iter().enumerate() {
        ctx.slot(x, y, item(num), None, num as u16);
    }
    let (hovered, shown_cursor) = ctx.finish(cursor_item);

    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

    // Deferred to the end of the frame, as `setTooltipForNextFrame` is: over
    // a carried item.
    let tooltip = onboarding_tooltip(
        slots,
        hovered,
        has_recipe_error && panel.is_hovering(cursor, ERROR_ICON),
    );
    if let Some(key) = tooltip {
        let text = crate::lang::translate(key).unwrap_or(key);
        let width = |t: &str| text_width_fn(t, FONT_SIZE);
        let lines = crate::ui::text_edit::split_lines(text, TOOLTIP_WIDTH, &width)
            .into_iter()
            .map(|(start, end)| TooltipLine::new(text[start..end].to_string(), WHITE))
            .collect();
        push_tooltip_lines(elements, cursor, screen_w, screen_h, gs, lines);
    }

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

/// `SmithingScreen.extractOnboardingTooltips`: the error's over its icon,
/// else what an empty input slot under the cursor wants.
fn onboarding_tooltip(
    slots: &[ItemStack],
    hovered: Option<u16>,
    error_hovered: bool,
) -> Option<&'static str> {
    let error = error_hovered.then_some("container.upgrade.error_tooltip");
    let Some(slot) = hovered else {
        return error;
    };
    let template = slots.first().is_some_and(ItemStack::is_present);
    let empty = slots.get(slot as usize).is_none_or(ItemStack::is_empty);
    if !template {
        return if slot == 0 {
            Some("container.upgrade.missing_template_tooltip")
        } else {
            error
        };
    }
    match (template_in(slots), empty, slot) {
        (Some(t), true, 1) => Some(t.base_description),
        (Some(t), true, 2) => Some(t.addition_description),
        _ => error,
    }
}

#[cfg(test)]
mod tests {
    use pomme_item::ItemStackData;

    use super::*;

    fn stack(kind: ItemKind) -> ItemStack {
        ItemStack::Present(ItemStackData::new(kind, 1))
    }

    #[test]
    fn the_hint_icons_change_every_30_ticks_and_follow_the_template() {
        let mut state = SmithingState::default();
        let trim = [stack(ItemKind::CoastArmorTrimSmithingTemplate)];
        for _ in 0..29 {
            state.tick(&trim);
        }
        let [template, base, addition] = &state.icons;
        assert_eq!(
            template.icons[template.index],
            SpriteId::EmptySmithingTemplateArmorTrim
        );
        assert_eq!(base.icons, ARMOR_TRIM.base_icons);
        assert_eq!(addition.icons.len(), 7);
        state.tick(&trim);
        assert_eq!(
            state.icons[1].icons[state.icons[1].index],
            SpriteId::EmptyChestplate
        );
        // A different template starts its icons over.
        state.tick(&[stack(ItemKind::NetheriteUpgradeSmithingTemplate)]);
        assert_eq!(state.icons[2].icons, [SpriteId::EmptyIngot]);
        assert_eq!(state.icons[1].index, 0);
    }

    #[test]
    fn empty_slots_ask_for_what_they_want() {
        let empty = [ItemStack::Empty, ItemStack::Empty, ItemStack::Empty];
        assert_eq!(
            onboarding_tooltip(&empty, Some(0), false),
            Some("container.upgrade.missing_template_tooltip")
        );
        assert_eq!(onboarding_tooltip(&empty, Some(1), false), None);
        let upgrade = [
            stack(ItemKind::NetheriteUpgradeSmithingTemplate),
            ItemStack::Empty,
            ItemStack::Empty,
        ];
        assert_eq!(
            onboarding_tooltip(&upgrade, Some(2), true),
            Some(NETHERITE_UPGRADE.addition_description)
        );
        assert_eq!(
            onboarding_tooltip(&upgrade, None, true),
            Some("container.upgrade.error_tooltip")
        );
    }
}
