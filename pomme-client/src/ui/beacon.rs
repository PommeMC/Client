//! The beacon screen (vanilla `BeaconScreen` + `BeaconMenu`): the pyramid's
//! powers to pick, paid for with one item from the payment slot.

use std::time::Instant;

use pomme_item::ItemStack;
use pomme_registry::builtin::ItemKind;

use super::common::{self, FONT_SIZE, push_focused_widget_tooltip, push_widget_tooltip};
use super::container::{
    ContainerInput, ContainerResult, DragState, Panel, SlotCtx, WidgetKeys, gesture_result,
    push_backdrop, push_cursor_stack,
};
use super::menu::helpers::step_ring;
use super::text::argb32;
use crate::mob_effect::{self, HASTE, JUMP_BOOST, REGENERATION, RESISTANCE, SPEED, STRENGTH};
use crate::player::inventory::item_resource_name;
use crate::player::menu_click::ContainerKind;
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::world::beacon::MAX_LEVELS;
use crate::world::block::item_model::ItemHolder;

const PANEL: (f32, f32) = (230.0, 219.0);
const PAYMENT_POS: (f32, f32) = (136.0, 110.0);
const INVENTORY_ORIGIN: (f32, f32) = (36.0, 137.0);
const BUTTON_SIZE: i32 = 22;
const BUTTON_STRIDE: i32 = 24;
const ICON_SIZE: f32 = 18.0;
const LABEL_COLOR: u32 = 0xFFE0_E0E0;

const DATA_LEVELS: usize = 0;
const DATA_PRIMARY: usize = 1;
const DATA_SECONDARY: usize = 2;

/// `BeaconBlockEntity.BEACON_EFFECTS`: the effects each pyramid level adds.
const EFFECTS: [&[u32]; MAX_LEVELS as usize] = [
    &[SPEED, HASTE],
    &[RESISTANCE, JUMP_BOOST],
    &[STRENGTH],
    &[REGENERATION],
];
const SECONDARY_TIER: usize = 3;

/// The payment items shown beside the slot.
const PAYMENTS: [(ItemKind, f32); 5] = [
    (ItemKind::NetheriteIngot, 20.0),
    (ItemKind::Emerald, 41.0),
    (ItemKind::Diamond, 63.0),
    (ItemKind::GoldIngot, 86.0),
    (ItemKind::IronIngot, 108.0),
];

/// The powers picked so far, and the keyboard's place among the buttons.
#[derive(Default)]
pub struct BeaconScreenState {
    /// The menu data the picks were last taken from.
    synced: [i16; 3],
    primary: Option<u32>,
    secondary: Option<u32>,
    focused: Option<usize>,
    /// The last input was Tab or an arrow, not a mouse button.
    keyboard: bool,
}

impl BeaconScreenState {
    /// The screen's `dataChanged` listener: any new data puts the picks back
    /// to the beacon's powers, which the menu holds as id + 1.
    fn sync(&mut self, data: [i16; 3]) {
        if data == self.synced {
            return;
        }
        let effect = |value: i16| u32::try_from(value - 1).ok();
        self.synced = data;
        self.primary = effect(data[DATA_PRIMARY]);
        self.secondary = effect(data[DATA_SECONDARY]);
    }

    fn levels(&self) -> i32 {
        i32::from(self.synced[DATA_LEVELS])
    }
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Action {
    Power {
        effect: u32,
        primary: bool,
    },
    /// The secondary button for the primary power at level II.
    Upgrade(u32),
    Confirm,
    Cancel,
}

#[derive(Clone, Copy, Debug)]
struct Button {
    /// `[x, y]` in the panel, in GUI units.
    at: [i32; 2],
    action: Action,
    visible: bool,
    active: bool,
}

/// The buttons in the order the screen adds them, as their state stands.
fn buttons(state: &BeaconScreenState, has_payment: bool) -> Vec<Button> {
    let mut buttons = Vec::new();
    let mut power = |x, y, action: Action, visible, tier: usize| {
        buttons.push(Button {
            at: [x, y],
            action,
            visible,
            active: visible && (tier as i32) < state.levels(),
        });
    };
    // Where `count` buttons centred on `centre` put their `i`th.
    let spread = |centre: i32, count: usize, i: usize| {
        let count = count as i32;
        let width = count * BUTTON_SIZE + (count - 1) * (BUTTON_STRIDE - BUTTON_SIZE);
        centre + i as i32 * BUTTON_STRIDE - width / 2
    };
    for (tier, effects) in EFFECTS.iter().enumerate().take(SECONDARY_TIER) {
        for (i, &effect) in effects.iter().enumerate() {
            let x = spread(76, effects.len(), i);
            let action = Action::Power {
                effect,
                primary: true,
            };
            power(x, 22 + tier as i32 * 25, action, true, tier);
        }
    }
    let secondaries = EFFECTS[SECONDARY_TIER];
    let count = secondaries.len() + 1;
    for (i, &effect) in secondaries.iter().enumerate() {
        let action = Action::Power {
            effect,
            primary: false,
        };
        power(spread(167, count, i), 47, action, true, SECONDARY_TIER);
    }
    power(
        spread(167, count, count - 1),
        47,
        Action::Upgrade(state.primary.unwrap_or(SPEED)),
        state.primary.is_some(),
        SECONDARY_TIER,
    );
    buttons.push(Button {
        at: [164, 107],
        action: Action::Confirm,
        visible: true,
        active: has_payment && state.primary.is_some(),
    });
    buttons.push(Button {
        at: [190, 107],
        action: Action::Cancel,
        visible: true,
        active: true,
    });
    buttons
}

fn is_selected(state: &BeaconScreenState, action: Action) -> bool {
    match action {
        Action::Power {
            effect,
            primary: true,
        } => state.primary == Some(effect),
        Action::Power { effect, .. } | Action::Upgrade(effect) => state.secondary == Some(effect),
        Action::Confirm | Action::Cancel => false,
    }
}

/// A button's `onPress`; true when it confirms or cancels, which closes the
/// screen.
fn press(state: &mut BeaconScreenState, action: Action) -> bool {
    match action {
        Action::Power {
            effect,
            primary: true,
        } if !is_selected(state, action) => {
            state.primary = Some(effect);
            if state.secondary != Some(effect) {
                state.secondary = None;
            }
        }
        Action::Power {
            effect,
            primary: false,
        }
        | Action::Upgrade(effect) => state.secondary = Some(effect),
        Action::Power { .. } => {}
        Action::Confirm | Action::Cancel => return true,
    }
    false
}

/// Where `Screen.keyPressed`'s Tab leaves the focus: the next button that can
/// take it, going round past the end.
fn tab_focus(buttons: &[Button], focused: Option<usize>, reverse: bool) -> Option<usize> {
    let mut at = focused;
    for _ in 0..=buttons.len() {
        let next = step_ring(at, buttons.len(), reverse);
        if buttons[next].active {
            return Some(next);
        }
        at = Some(next);
    }
    focused
}

#[derive(Clone, Copy)]
enum Arrow {
    Up,
    Down,
    Left,
    Right,
}

/// Where an arrow key leaves the focus (vanilla
/// `ContainerEventHandler.handleArrowNavigation` over equal-sized buttons).
fn arrow_focus(buttons: &[Button], focused: Option<usize>, arrow: Arrow) -> Option<usize> {
    let (axis, sign) = match arrow {
        Arrow::Up => (1, -1),
        Arrow::Down => (1, 1),
        Arrow::Left => (0, -1),
        Arrow::Right => (0, 1),
    };
    let across = 1 - axis;
    let others = || {
        buttons
            .iter()
            .enumerate()
            .filter(move |&(i, button)| button.active && Some(i) != focused)
    };
    let order = |button: &Button| (sign * button.at[axis], button.at[across]);
    let Some(from) = focused.map(|i| buttons[i].at) else {
        return others().min_by_key(|(_, b)| order(b)).map(|(i, _)| i);
    };
    others()
        .filter(|(_, b)| {
            (b.at[across] - from[across]).abs() < BUTTON_SIZE
                && sign * (b.at[axis] - from[axis]) > 0
        })
        .min_by_key(|(_, b)| order(b))
        .or_else(|| {
            // Failing one straight ahead, the nearest whose near side lies
            // past the focused button's far side.
            others()
                .filter_map(|(i, b)| {
                    let along = sign * (b.at[axis] - from[axis]) - (BUTTON_SIZE - 1);
                    let aside = b.at[across] - from[across];
                    (along > 0).then_some(((i, b), along * along + aside * aside))
                })
                .min_by_key(|&(_, distance)| distance)
                .map(|(found, _)| found)
        })
        .map(|(i, _)| i)
        .or(focused)
}

fn navigate(buttons: &[Button], focused: Option<usize>, keys: WidgetKeys) -> Option<usize> {
    let arrow = [
        (keys.up, Arrow::Up),
        (keys.down, Arrow::Down),
        (keys.left, Arrow::Left),
        (keys.right, Arrow::Right),
    ]
    .into_iter()
    .find_map(|(pressed, arrow)| pressed.then_some(arrow));
    if keys.tab {
        tab_focus(buttons, focused, keys.shift)
    } else if let Some(arrow) = arrow {
        arrow_focus(buttons, focused, arrow)
    } else {
        focused
    }
}

fn translated(key: &str, fallback: &str) -> String {
    crate::lang::translate(key).unwrap_or(fallback).to_owned()
}

fn tooltip(action: Action) -> String {
    let effect_name = |effect| {
        mob_effect::info(effect).map_or_else(String::new, |info| {
            translated(&format!("effect.minecraft.{}", info.name), info.name)
        })
    };
    match action {
        Action::Power { effect, .. } => effect_name(effect),
        Action::Upgrade(effect) => format!("{} II", effect_name(effect)),
        Action::Confirm => translated("gui.done", "Done"),
        Action::Cancel => translated("gui.cancel", "Cancel"),
    }
}

fn draw_button(
    elements: &mut Vec<MenuElement>,
    panel: &Panel,
    button: &Button,
    selected: bool,
    highlighted: bool,
) {
    let [x, y] = button.at.map(|v| v as f32);
    let size = BUTTON_SIZE as f32;
    let background = if !button.active {
        SpriteId::BeaconButtonDisabled
    } else if selected {
        SpriteId::BeaconButtonSelected
    } else if highlighted {
        SpriteId::BeaconButtonHighlighted
    } else {
        SpriteId::BeaconButton
    };
    panel.image(elements, background, x, y, size, size);
    let icon = match button.action {
        Action::Power { effect, .. } | Action::Upgrade(effect) => SpriteId::MobEffect(effect as u8),
        Action::Confirm => SpriteId::BeaconConfirm,
        Action::Cancel => SpriteId::BeaconCancel,
    };
    panel.image(elements, icon, x + 2.0, y + 2.0, ICON_SIZE, ICON_SIZE);
}

/// The screen's frame: the container interactions, and what its buttons did.
pub struct BeaconFrame {
    pub container: ContainerResult,
    /// The cursor is over an inactive button.
    pub not_allowed: bool,
    /// A button was pressed, which clicks.
    pub pressed: bool,
    /// The powers confirmed, to tell the server.
    pub confirmed: Option<(Option<u32>, Option<u32>)>,
}

#[allow(clippy::too_many_arguments)]
pub fn build_beacon(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    cursor: (f32, f32),
    input: &ContainerInput,
    keys: WidgetKeys,
    kind: ContainerKind,
    slots: &[ItemStack],
    data: &[i16],
    state: &mut BeaconScreenState,
    cursor_item: &ItemStack,
    drag: &mut Option<DragState>,
    last_click: &mut Option<(u16, Instant)>,
    gs: f32,
    text_width: &dyn Fn(&str, f32) -> f32,
) -> BeaconFrame {
    state.sync([data[DATA_LEVELS], data[DATA_PRIMARY], data[DATA_SECONDARY]]);
    let panel = push_backdrop(elements, screen_w, screen_h, gs, PANEL.0, PANEL.1);
    panel.image(
        elements,
        SpriteId::BeaconBackground,
        0.0,
        0.0,
        PANEL.0,
        PANEL.1,
    );
    for (item, x) in PAYMENTS {
        common::push_item_glyph(
            elements,
            panel.rect([x, 109.0, 16.0, 16.0]),
            item_resource_name(item),
            None,
            Some(ItemHolder::RIGHT_HANDED),
        );
    }

    let has_payment = slots.first().is_some_and(ItemStack::is_present);
    let shown = buttons(state, has_payment);
    let over = |button: &Button| {
        let [x, y] = button.at.map(|v| v as f32);
        let size = BUTTON_SIZE as f32;
        button.visible && panel.holds(cursor, [x, y, size, size])
    };
    let hovered_button = shown.iter().position(over);
    state.focused = navigate(&shown, state.focused, keys);
    if keys.tab || keys.up || keys.down || keys.left || keys.right {
        state.keyboard = true;
    } else if input.mouse_pressed {
        state.keyboard = false;
    }

    // `mouseClicked` (the left button) and `keyPressed` on the focused button.
    let clicked = hovered_button.filter(|&i| input.left_pressed && shown[i].active);
    if clicked.is_some() {
        state.focused = clicked;
    }
    let pressed = clicked.or_else(|| {
        state
            .focused
            .filter(|&i| keys.select && shown[i].visible && shown[i].active)
    });
    let mut closes = false;
    let mut confirmed = None;
    if let Some(i) = pressed {
        let action = shown[i].action;
        closes = press(state, action);
        if action == Action::Confirm {
            confirmed = Some((state.primary, state.secondary));
        }
    }

    // A press changes which buttons are selected and active this frame.
    let shown = buttons(state, has_payment);
    for (i, button) in shown.iter().enumerate().filter(|(_, b)| b.visible) {
        let highlighted = over(button) || state.focused == Some(i);
        let selected = is_selected(state, button.action);
        draw_button(elements, &panel, button, selected, highlighted);
    }

    for (key, fallback, x) in [
        ("block.minecraft.beacon.primary", "Primary Power", 62.0),
        ("block.minecraft.beacon.secondary", "Secondary Power", 169.0),
    ] {
        let text = translated(key, fallback);
        let width = text_width(&text, FONT_SIZE);
        let [x, y, _, _] = panel.rect([x - (width / 2.0).floor(), 10.0, 0.0, 0.0]);
        elements.push(MenuElement::Text {
            x,
            y,
            text,
            scale: FONT_SIZE * panel.scale,
            color: argb32(LABEL_COLOR),
            centered: false,
        });
    }

    let mut slot_ctx = SlotCtx::new(elements, &panel, cursor, kind, slots, cursor_item, drag);
    slot_ctx.player_rows_at(slots, 1, 28, INVENTORY_ORIGIN.0, INVENTORY_ORIGIN.1);
    let payment = slots.first().unwrap_or(&ItemStack::Empty);
    slot_ctx.slot(PAYMENT_POS.0, PAYMENT_POS.1, payment, None, 0);
    let (hovered, shown_cursor) = slot_ctx.finish(cursor_item);
    push_cursor_stack(elements, cursor, panel.scale, &shown_cursor);

    // The focused widget's tooltip replaces the hovered one's.
    let keyboard_focused = state
        .focused
        .filter(|&i| state.keyboard && shown[i].visible);
    if let Some(i) = keyboard_focused.or(hovered_button) {
        let button = &shown[i];
        let [x, y] = button.at.map(|v| v as f32);
        let size = BUTTON_SIZE as f32;
        let rect = panel.rect([x, y, size, size]);
        let text = tooltip(button.action);
        if hovered_button == Some(i) {
            let widget = (rect[1], rect[3]);
            push_widget_tooltip(elements, cursor, screen_w, screen_h, gs, &text, widget);
        } else {
            push_focused_widget_tooltip(elements, rect, screen_w, screen_h, gs, &text);
        }
    }

    let mut container = if clicked.is_some() || closes {
        ContainerResult {
            clicked_outside: closes,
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
    container.pointer = hovered_button.is_some_and(|i| shown[i].active);
    BeaconFrame {
        container,
        not_allowed: hovered_button.is_some_and(|i| !shown[i].active),
        pressed: pressed.is_some(),
        confirmed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn state(levels: i16) -> BeaconScreenState {
        let mut state = BeaconScreenState::default();
        state.sync([levels, 0, 0]);
        state
    }

    fn press_button(state: &mut BeaconScreenState, button: usize) {
        let action = buttons(state, false)[button].action;
        press(state, action);
    }

    fn active(state: &BeaconScreenState, has_payment: bool) -> Vec<usize> {
        buttons(state, has_payment)
            .iter()
            .enumerate()
            .filter_map(|(i, button)| button.active.then_some(i))
            .collect()
    }

    const SPEED_BUTTON: usize = 0;
    const HASTE_BUTTON: usize = 1;
    const RESISTANCE_BUTTON: usize = 2;
    const STRENGTH_BUTTON: usize = 4;
    const UPGRADE: usize = 6;
    const CONFIRM: usize = 7;
    const CANCEL: usize = 8;

    #[test]
    fn buttons_sit_where_the_screen_puts_them() {
        let at: Vec<_> = buttons(&state(0), false).iter().map(|b| b.at).collect();
        assert_eq!(
            at,
            [
                [53, 22],
                [77, 22],
                [53, 47],
                [77, 47],
                [65, 72],
                [144, 47],
                [168, 47],
                [164, 107],
                [190, 107],
            ]
        );
    }

    #[test]
    fn each_level_of_pyramid_opens_its_powers() {
        assert_eq!(active(&state(0), false), [CANCEL]);
        assert_eq!(active(&state(1), false), [0, 1, CANCEL]);
        assert_eq!(active(&state(3), false), [0, 1, 2, 3, 4, CANCEL]);
        assert_eq!(active(&state(4), false), [0, 1, 2, 3, 4, 5, CANCEL]);
    }

    #[test]
    fn a_picked_primary_offers_its_upgrade_and_takes_payment() {
        let mut state = state(4);
        press_button(&mut state, SPEED_BUTTON);
        assert!(active(&state, false).contains(&UPGRADE));
        assert!(!active(&state, false).contains(&CONFIRM));
        assert!(active(&state, true).contains(&CONFIRM));
        press_button(&mut state, UPGRADE);
        assert_eq!(state.secondary, Some(SPEED));
        // Another primary drops a secondary that was the old one's upgrade.
        press_button(&mut state, HASTE_BUTTON);
        assert_eq!((state.primary, state.secondary), (Some(HASTE), None));
    }

    #[test]
    fn new_menu_data_puts_the_picks_back() {
        let mut state = state(4);
        state.sync([4, 1, 10]);
        assert_eq!(
            (state.primary, state.secondary),
            (Some(SPEED), Some(REGENERATION))
        );
        press_button(&mut state, STRENGTH_BUTTON);
        state.sync([4, 1, 10]);
        assert_eq!(state.primary, Some(STRENGTH));
        state.sync([4, -1, 0]);
        assert_eq!((state.primary, state.secondary), (None, None));
    }

    #[test]
    fn tab_and_arrows_move_over_active_buttons() {
        let shown = buttons(&state(2), false);
        assert_eq!(tab_focus(&shown, None, false), Some(SPEED_BUTTON));
        assert_eq!(tab_focus(&shown, None, true), Some(CANCEL));
        assert_eq!(tab_focus(&shown, Some(3), false), Some(CANCEL));
        assert_eq!(tab_focus(&shown, Some(CANCEL), false), Some(SPEED_BUTTON));
        let arrow = |from, arrow| arrow_focus(&shown, from, arrow);
        assert_eq!(arrow(None, Arrow::Down), Some(SPEED_BUTTON));
        assert_eq!(arrow(None, Arrow::Up), Some(CANCEL));
        assert_eq!(arrow(Some(SPEED_BUTTON), Arrow::Right), Some(HASTE_BUTTON));
        assert_eq!(
            arrow(Some(SPEED_BUTTON), Arrow::Down),
            Some(RESISTANCE_BUTTON)
        );
        assert_eq!(arrow(Some(HASTE_BUTTON), Arrow::Right), Some(CANCEL));
        assert_eq!(arrow(Some(SPEED_BUTTON), Arrow::Up), Some(SPEED_BUTTON));
    }
}
