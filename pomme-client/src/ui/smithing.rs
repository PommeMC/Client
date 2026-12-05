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
use crate::renderer::EntityPreview;
use crate::renderer::pipelines::entity_renderer::EntityRenderInfo;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId, TooltipLine};

/// `SmithingScreen`'s error icon, `[x, y, w, h]`.
const ERROR_ICON: [f32; 4] = [65.0, 46.0, 28.0, 21.0];
/// The input slots' positions (`SmithingMenu`'s `*_X_PLACEMENT` at
/// `SLOT_Y_PLACEMENT`), then the result's.
const SLOTS: [(f32, f32); 4] = [(8.0, 48.0), (26.0, 48.0), (44.0, 48.0), (98.0, 48.0)];
/// `SmithingScreen.TOOLTIP_WIDTH`.
const TOOLTIP_WIDTH: f32 = 115.0;
/// `SmithingScreen.ARMOR_STAND_LEFT`, `_TOP`, `_RIGHT` and `_BOTTOM`.
const ARMOR_STAND_BOX: [f32; 4] = [121.0, 20.0, 161.0, 80.0];
/// `SmithingScreen.ARMOR_STAND_SCALE`.
const ARMOR_STAND_SCALE: f32 = 25.0;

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

pub struct SmithingResult {
    pub container: ContainerResult,
    pub armor_stand: EntityPreview,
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
) -> SmithingResult {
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
    // The armor stand, last in `extractBackground`: under the slots, the
    // carried item and the tooltips.
    elements.push(MenuElement::PictureInPicture);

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

    let container = gesture_result(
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
    SmithingResult {
        container,
        armor_stand: armor_stand_preview(&panel, item(SLOTS.len() - 1)),
    }
}

/// `SmithingScreen.updateArmorStandPreview`: an armor stand with arms and
/// no base plate, wearing the result if it's armor, else holding it in its
/// left hand, posed as `extractBackground` draws it.
// TODO: a head result with no equipment asset goes on as a head item
// (`updateForTopItem`); no vanilla recipe makes one.
fn armor_stand_preview(panel: &Panel, result: &ItemStack) -> EntityPreview {
    use glam::{Mat4, Vec3};

    use crate::renderer::pipelines::entity_renderer::{ARMOR_SLOTS, armor_render_info};

    let equipped = result
        .component::<pomme_item::components::Equippable>()
        .map(|equippable| equippable.slot);
    let mut armor = [const { None }; 4];
    let mut held_items = [None, None];
    match ARMOR_SLOTS.iter().position(|&slot| Some(slot) == equipped) {
        Some(i) => armor[i] = armor_render_info(Some(result), ARMOR_SLOTS[i]),
        None => held_items[1] = crate::player::inventory::held_stack(result),
    }

    let [x0, y0, x1, y1] = ARMOR_STAND_BOX;
    let s = panel.scale;
    let centre = Vec3::new(
        panel.ox + (x0 + x1) / 2.0 * s,
        panel.oy + (y0 + y1) / 2.0 * s,
        0.0,
    );
    let scale = s * ARMOR_STAND_SCALE;
    // `PictureInPictureRenderer.prepare`'s box pose, then `GuiEntityRenderer`'s
    // `ARMOR_STAND_TRANSLATION` and `ARMOR_STAND_ANGLE`.
    let gui_pose = Mat4::from_translation(centre)
        * Mat4::from_scale(Vec3::new(scale, scale, -scale))
        * Mat4::from_translation(Vec3::Y)
        * Mat4::from_rotation_x(0.43633232)
        * Mat4::from_rotation_z(std::f32::consts::PI);
    let body_y_rot_deg = 210.0;
    EntityPreview {
        rect: [
            x0 * s + panel.ox,
            y0 * s + panel.oy,
            (x1 - x0) * s,
            (y1 - y0) * s,
        ],
        info: EntityRenderInfo {
            entity_kind: pomme_registry::builtin::EntityKind::ArmorStand,
            body_y_rot_deg,
            head_x_rot_deg: 25.0,
            armor,
            held_items,
            armor_stand: crate::renderer::entity_model::ArmorStandPose {
                poses: crate::entity::ArmorStandState::default().poses,
                show_arms: true,
                show_base_plate: false,
                y_rot_deg: body_y_rot_deg,
            },
            // `GuiGraphicsExtractor.entity`'s full-bright light.
            light: crate::renderer::chunk::block_lighter::LightLevels::FULL_BRIGHT,
            skip_cull: true,
            gui_pose: Some(gui_pose),
            ..EntityRenderInfo::default()
        },
    }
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

    fn panel() -> Panel {
        Panel {
            scale: 2.0,
            ox: 100.0,
            oy: 50.0,
            w: 352.0,
            h: 332.0,
        }
    }

    #[test]
    fn the_preview_wears_armor_and_holds_anything_else_in_its_left_hand() {
        let worn = armor_stand_preview(&panel(), &stack(ItemKind::NetheriteChestplate));
        assert!(worn.info.armor[1].is_some());
        assert_eq!(worn.info.held_items, [None, None]);
        let held = armor_stand_preview(&panel(), &stack(ItemKind::NetheriteSword));
        assert!(held.info.armor.iter().all(Option::is_none));
        assert_eq!(
            held.info.held_items[1].as_ref().unwrap().kind,
            ItemKind::NetheriteSword
        );
        // The box, at the panel's scale.
        assert_eq!(held.rect, [342.0, 90.0, 80.0, 120.0]);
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
