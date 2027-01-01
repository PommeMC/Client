//! Vanilla `StructureBlockEditScreen`.

use pomme_protocol::serverbound::{StructureBlockUpdate, StructureUpdateType};
use winit::keyboard::KeyCode;

use crate::lang::translate;
use crate::position::BlockPos;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common::{
    FONT_SIZE, WHITE, gui_half_width, hit_test, push_button, push_edit_box, rgb,
};
use crate::ui::container::push_transparent_background;
use crate::ui::menu::helpers::focus_cursor;
use crate::ui::text_edit::{SystemClipboard, TextFieldState, TextInputEvent};
use crate::world::structure_block::{Mirror, Rotation, StructureBlock, StructureMode};

const LABEL: [f32; 4] = rgb(0xA0A0A0);
const DEFAULT_MODES: [StructureMode; 3] = [
    StructureMode::Save,
    StructureMode::Load,
    StructureMode::Corner,
];

/// How the screen closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Close {
    Send(StructureUpdateType),
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Field {
    Name,
    PosX,
    PosY,
    PosZ,
    SizeX,
    SizeY,
    SizeZ,
    Integrity,
    Seed,
    Data,
}

impl Field {
    const ALL: [Self; 10] = [
        Self::Name,
        Self::PosX,
        Self::PosY,
        Self::PosZ,
        Self::SizeX,
        Self::SizeY,
        Self::SizeZ,
        Self::Integrity,
        Self::Seed,
        Self::Data,
    ];

    /// Bounds in GUI units, from the screen's horizontal middle.
    fn rect(self, mid: f32) -> [f32; 4] {
        let column = |i: usize, y| [mid - 152.0 + 80.0 * i as f32, y, 80.0, 20.0];
        match self {
            Self::Name => [mid - 152.0, 40.0, 300.0, 20.0],
            Self::PosX => column(0, 80.0),
            Self::PosY => column(1, 80.0),
            Self::PosZ => column(2, 80.0),
            Self::SizeX | Self::Integrity => column(0, 120.0),
            Self::SizeY | Self::Seed => column(1, 120.0),
            Self::SizeZ => column(2, 120.0),
            Self::Data => [mid - 152.0, 120.0, 240.0, 20.0],
        }
    }

    fn max_length(self) -> usize {
        match self {
            Self::Name | Self::Data => 128,
            Self::Seed => 31,
            _ => 15,
        }
    }

    fn visible(self, mode: StructureMode) -> bool {
        use StructureMode::*;
        match self {
            Self::Name => mode != Data,
            Self::PosX | Self::PosY | Self::PosZ => matches!(mode, Save | Load),
            Self::SizeX | Self::SizeY | Self::SizeZ => mode == Save,
            Self::Integrity | Self::Seed => mode == Load,
            Self::Data => mode == Data,
        }
    }
}

/// The screen's children, in the order they were added (the tab order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Widget {
    Done,
    Cancel,
    Save,
    Load,
    Mode,
    Detect,
    IncludeEntities,
    Strict,
    Mirror,
    ShowAir,
    ShowBoundingBox,
    Rotation(Rotation),
    Field(Field),
}

impl Widget {
    fn all() -> impl Iterator<Item = Self> {
        [
            Self::Done,
            Self::Cancel,
            Self::Save,
            Self::Load,
            Self::Mode,
            Self::Detect,
            Self::IncludeEntities,
            Self::Strict,
            Self::Mirror,
            Self::ShowAir,
            Self::ShowBoundingBox,
        ]
        .into_iter()
        .chain(Rotation::ALL.map(Self::Rotation))
        .chain(Field::ALL.map(Self::Field))
    }

    fn rect(self, mid: f32) -> [f32; 4] {
        let right = |y| [mid + 104.0, y, 50.0, 20.0];
        match self {
            Self::Done => [mid - 154.0, 210.0, 150.0, 20.0],
            Self::Cancel => [mid + 4.0, 210.0, 150.0, 20.0],
            Self::Save | Self::Load => right(185.0),
            Self::Mode => [mid - 154.0, 185.0, 50.0, 20.0],
            Self::Detect | Self::Strict => right(120.0),
            Self::IncludeEntities => right(160.0),
            Self::Mirror => [mid - 20.0, 185.0, 40.0, 20.0],
            Self::ShowAir | Self::ShowBoundingBox => right(80.0),
            Self::Rotation(rotation) => {
                let x = match rotation {
                    Rotation::None => -102.0,
                    Rotation::Clockwise90 => -61.0,
                    Rotation::Clockwise180 => 21.0,
                    Rotation::Counterclockwise90 => 62.0,
                };
                [mid + x, 185.0, 40.0, 20.0]
            }
            Self::Field(field) => field.rect(mid),
        }
    }

    /// `updateMode`.
    fn visible(self, mode: StructureMode) -> bool {
        use StructureMode::*;
        match self {
            Self::Done | Self::Cancel | Self::Mode => true,
            Self::Save | Self::Detect | Self::ShowAir => mode == Save,
            Self::Load | Self::Strict | Self::Mirror | Self::ShowBoundingBox => mode == Load,
            Self::Rotation(_) => mode == Load,
            Self::IncludeEntities => matches!(mode, Save | Load),
            Self::Field(field) => field.visible(mode),
        }
    }
}

/// The settings the buttons hold, which `onCancel` also puts back.
#[derive(Clone, Copy)]
struct Toggles {
    mirror: Mirror,
    rotation: Rotation,
    mode: StructureMode,
    ignore_entities: bool,
    strict: bool,
    show_air: bool,
    show_bounding_box: bool,
}

impl Toggles {
    fn of(structure: &StructureBlock) -> Self {
        Self {
            mirror: structure.mirror,
            rotation: structure.rotation,
            mode: structure.mode,
            ignore_entities: structure.ignore_entities,
            strict: structure.strict,
            show_air: structure.show_air,
            show_bounding_box: structure.show_bounding_box,
        }
    }

    fn apply(self, structure: &mut StructureBlock) {
        structure.mirror = self.mirror;
        structure.rotation = self.rotation;
        structure.mode = self.mode;
        structure.ignore_entities = self.ignore_entities;
        structure.strict = self.strict;
        structure.show_air = self.show_air;
        structure.show_bounding_box = self.show_bounding_box;
    }
}

pub struct StructureBlockEditState {
    pub pos: BlockPos,
    /// The block entity, which the buttons change as they are pressed; kept
    /// in step with the level's copy by the caller.
    pub structure: StructureBlock,
    initial: Toggles,
    /// Each button's own value: the cycle buttons' and the mode
    /// `updateMode` last showed, and the rotation whose button
    /// `updateDirectionButtons` last made inactive.
    buttons: Toggles,
    /// The mode `CycleButton`'s index into whichever list is selected; -1
    /// when it opened on a mode the default list lacks.
    mode_index: i32,
    fields: [TextFieldState; 10],
    focus: Widget,
    /// A button was pressed: `AbstractButton.playDownSound` is due.
    pub click_sound: bool,
}

impl StructureBlockEditState {
    /// `init`; `width` is `Font.width` in pixels at `gs`.
    pub fn new(
        pos: BlockPos,
        structure: StructureBlock,
        gs: f32,
        width: &dyn Fn(&str) -> f32,
    ) -> Self {
        let values = |field| match field {
            Field::Name => structure.name.clone(),
            Field::PosX => structure.pos.x.to_string(),
            Field::PosY => structure.pos.y.to_string(),
            Field::PosZ => structure.pos.z.to_string(),
            Field::SizeX => structure.size.x.to_string(),
            Field::SizeY => structure.size.y.to_string(),
            Field::SizeZ => structure.size.z.to_string(),
            Field::Integrity => format_integrity(structure.integrity),
            Field::Seed => structure.seed.to_string(),
            Field::Data => structure.metadata.clone(),
        };
        let mut fields = Field::ALL.map(|field| {
            let mut state = TextFieldState::new(field.max_length());
            state.set_value(&values(field), inner_width(field, gs), width);
            state
        });
        fields[Field::Name as usize].set_focused(true);
        Self {
            pos,
            initial: Toggles::of(&structure),
            buttons: Toggles::of(&structure),
            mode_index: DEFAULT_MODES
                .iter()
                .position(|&mode| mode == structure.mode)
                .map_or(-1, |i| i as i32),
            structure,
            fields,
            focus: Widget::Field(Field::Name),
            click_sound: false,
        }
    }

    fn field(&self, field: Field) -> &str {
        self.fields[field as usize].value()
    }

    /// `AbstractWidget.isActive`.
    fn active(&self, widget: Widget) -> bool {
        widget.visible(self.buttons.mode)
            && !matches!(widget, Widget::Rotation(rotation) if rotation == self.buttons.rotation)
    }

    /// `sendToServer`'s packet.
    pub fn packet(&self, update_type: StructureUpdateType) -> StructureBlockUpdate {
        let coordinate = |field| parse_coordinate(self.field(field)) as i8;
        StructureBlockUpdate {
            pos: (self.pos.x, self.pos.y, self.pos.z),
            update_type,
            mode: self.structure.mode as u32,
            name: self.field(Field::Name).to_owned(),
            offset: [Field::PosX, Field::PosY, Field::PosZ].map(coordinate),
            size: [Field::SizeX, Field::SizeY, Field::SizeZ].map(coordinate),
            mirror: self.structure.mirror as u32,
            rotation: self.structure.rotation as u32,
            data: self.field(Field::Data).to_owned(),
            ignore_entities: self.structure.ignore_entities,
            strict: self.structure.strict,
            show_air: self.structure.show_air,
            show_bounding_box: self.structure.show_bounding_box,
            integrity: parse_integrity(self.field(Field::Integrity)),
            seed: parse_seed(self.field(Field::Seed)),
        }
    }

    /// `onCancel`.
    pub fn cancel(&mut self) {
        self.initial.apply(&mut self.structure);
    }

    /// A widget's `onPress`; `back` cycles a `CycleButton` backwards
    /// (shift held), `alt` selects the mode list with Data in it.
    fn press(&mut self, widget: Widget, back: bool, alt: bool) -> Option<Close> {
        let structure = &mut self.structure;
        let buttons = &mut self.buttons;
        let send_in = |mode, update| (structure.mode == mode).then_some(Close::Send(update));
        match widget {
            Widget::Done => return Some(Close::Send(StructureUpdateType::UpdateData)),
            Widget::Cancel => {
                self.cancel();
                return Some(Close::Cancel);
            }
            Widget::Save => return send_in(StructureMode::Save, StructureUpdateType::SaveArea),
            Widget::Load => return send_in(StructureMode::Load, StructureUpdateType::LoadArea),
            Widget::Detect => return send_in(StructureMode::Save, StructureUpdateType::ScanArea),
            Widget::Mode => {
                let modes: &[StructureMode] = if alt {
                    &StructureMode::ALL
                } else {
                    &DEFAULT_MODES
                };
                let delta = if back { -1 } else { 1 };
                self.mode_index = (self.mode_index + delta).rem_euclid(modes.len() as i32);
                buttons.mode = modes[self.mode_index as usize];
                structure.mode = buttons.mode;
                if buttons.mode == StructureMode::Load {
                    buttons.rotation = structure.rotation;
                }
            }
            Widget::IncludeEntities => {
                buttons.ignore_entities = !buttons.ignore_entities;
                structure.ignore_entities = buttons.ignore_entities;
            }
            Widget::Strict => {
                buttons.strict = !buttons.strict;
                structure.strict = buttons.strict;
            }
            Widget::Mirror => {
                let i = buttons.mirror as i32 + if back { -1 } else { 1 };
                buttons.mirror = Mirror::ALL[i.rem_euclid(Mirror::ALL.len() as i32) as usize];
                structure.mirror = buttons.mirror;
            }
            Widget::ShowAir => {
                buttons.show_air = !buttons.show_air;
                structure.show_air = buttons.show_air;
            }
            Widget::ShowBoundingBox => {
                buttons.show_bounding_box = !buttons.show_bounding_box;
                structure.show_bounding_box = buttons.show_bounding_box;
            }
            Widget::Rotation(rotation) => {
                structure.rotation = rotation;
                buttons.rotation = rotation;
            }
            Widget::Field(_) => {}
        }
        None
    }

    /// `Screen.keyPressed` and `charTyped`, through the focused widget.
    pub fn handle_text_input(
        &mut self,
        events: &[TextInputEvent],
        gs: f32,
        width: &dyn Fn(&str) -> f32,
    ) -> Option<Close> {
        for event in events {
            match event {
                TextInputEvent::Key {
                    code: KeyCode::Tab,
                    mods,
                } => self.step_focus(mods.shift),
                TextInputEvent::Key { code, mods }
                    if !matches!(self.focus, Widget::Field(_))
                        && self.active(self.focus)
                        && matches!(
                            code,
                            KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space
                        ) =>
                {
                    self.click_sound = true;
                    if let Some(close) = self.press(self.focus, mods.shift, mods.alt) {
                        return Some(close);
                    }
                }
                TextInputEvent::Key {
                    code: KeyCode::Enter | KeyCode::NumpadEnter,
                    ..
                } => return Some(Close::Send(StructureUpdateType::UpdateData)),
                _ => {
                    let Widget::Field(field) = self.focus else {
                        continue;
                    };
                    if !field.visible(self.buttons.mode) {
                        continue;
                    }
                    let state = &mut self.fields[field as usize];
                    if let TextInputEvent::Char(c) = event
                        && field == Field::Name
                        && !valid_name_char(state.value(), *c, state.cursor())
                    {
                        continue;
                    }
                    state.handle(event, &mut SystemClipboard, inner_width(field, gs), width);
                }
            }
        }
        None
    }

    /// Tab navigation: the next visible, active child, wrapping at the ends.
    fn step_focus(&mut self, reverse: bool) {
        let widgets: Vec<Widget> = Widget::all().collect();
        let n = widgets.len();
        let current = widgets.iter().position(|&w| w == self.focus).unwrap_or(0);
        let next = (1..=n)
            .map(|step| {
                let i = if reverse {
                    current + n - step
                } else {
                    current + step
                };
                widgets[i % n]
            })
            .find(|&widget| self.active(widget));
        if let Some(next) = next {
            self.set_focus(next);
        }
    }

    fn set_focus(&mut self, widget: Widget) {
        self.focus = widget;
        if let Widget::Field(field) = widget {
            self.fields[field as usize].set_focused(true);
        }
    }

    /// The first active child under the cursor (`getChildAt`), in pixels.
    fn child_at(&self, mid: f32, gs: f32, cursor: (f32, f32)) -> Option<Widget> {
        Widget::all().find(|&widget| {
            self.active(widget) && hit_test(cursor, widget.rect(mid).map(|v| v * gs))
        })
    }

    /// Takes this frame's click and wheel, then draws the screen. `width` is
    /// `Font.width` in pixels at `gs`.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        input: ScreenInput,
        width: &dyn Fn(&str) -> f32,
    ) -> Option<Close> {
        let mid = gui_half_width(screen_w, gs) / gs;
        let hovered = self.child_at(mid, gs, cursor);
        if input.clicked
            && let Some(widget) = hovered
        {
            if let Widget::Field(field) = widget {
                let state = &mut self.fields[field as usize];
                let inner = inner_width(field, gs);
                let rel_x = cursor.0 - (field.rect(mid)[0] + 4.0) * gs;
                let at = state.pos_from_click(rel_x, inner, width);
                state.on_click(at, input.shift, inner, width);
            } else {
                self.click_sound = true;
                if let Some(close) = self.press(widget, input.shift, input.alt) {
                    return Some(close);
                }
            }
            self.set_focus(widget);
        }
        if input.scroll != 0.0
            && let Some(
                widget @ (Widget::Mode
                | Widget::IncludeEntities
                | Widget::Strict
                | Widget::Mirror
                | Widget::ShowAir
                | Widget::ShowBoundingBox),
            ) = hovered
        {
            self.press(widget, input.scroll > 0.0, input.alt);
        }
        self.draw(elements, screen_w, screen_h, gs, mid, cursor, width);
        None
    }

    #[allow(clippy::too_many_arguments)]
    fn draw(
        &self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        mid: f32,
        cursor: (f32, f32),
        width: &dyn Fn(&str) -> f32,
    ) {
        push_transparent_background(elements, screen_w, screen_h);
        let fs = FONT_SIZE * gs;
        for widget in Widget::all().filter(|w| w.visible(self.buttons.mode)) {
            let [x, y, w, h] = widget.rect(mid).map(|v| v * gs);
            if let Widget::Field(field) = widget {
                let state = &self.fields[field as usize];
                let text_width = |s: &str, _| width(s);
                push_edit_box(
                    elements,
                    field.rect(mid),
                    gs,
                    state,
                    self.focus == widget,
                    &text_width,
                );
                continue;
            }
            let hovered = hit_test(cursor, [x, y, w, h]);
            let at = focus_cursor(self.focus == widget, hovered, x, y, w, h, cursor);
            push_button(
                elements,
                at,
                x,
                y,
                w,
                h,
                gs,
                fs,
                &self.label(widget),
                self.active(widget),
            );
        }

        let text = |elements: &mut Vec<MenuElement>, s: &str, x: f32, y: f32, color, centered| {
            elements.push(MenuElement::Text {
                x: x * gs,
                y: y * gs,
                text: s.to_owned(),
                scale: fs,
                color,
                centered,
            });
        };
        let label = |elements: &mut Vec<MenuElement>, key: &str, y: f32| {
            text(elements, tr(key), mid - 153.0, y, LABEL, false);
        };
        let right_label = |elements: &mut Vec<MenuElement>, key: &str, y: f32| {
            let s = tr(key);
            text(elements, s, mid + 154.0 - width(s) / gs, y, LABEL, false);
        };
        text(
            elements,
            tr("block.minecraft.structure_block"),
            mid,
            10.0,
            WHITE,
            true,
        );
        let mode = self.structure.mode;
        if mode != StructureMode::Data {
            label(elements, "structure_block.structure_name", 30.0);
        }
        if matches!(mode, StructureMode::Load | StructureMode::Save) {
            label(elements, "structure_block.position", 70.0);
            right_label(elements, "structure_block.include_entities", 150.0);
        }
        match mode {
            StructureMode::Save => {
                label(elements, "structure_block.size", 110.0);
                right_label(elements, "structure_block.detect_size", 110.0);
                right_label(elements, "structure_block.show_air", 70.0);
            }
            StructureMode::Load => {
                label(elements, "structure_block.integrity", 110.0);
                right_label(elements, "structure_block.strict", 110.0);
                right_label(elements, "structure_block.show_boundingbox", 70.0);
            }
            StructureMode::Data => label(elements, "structure_block.custom_data", 110.0),
            StructureMode::Corner => {}
        }
        let info = format!("structure_block.mode_info.{}", mode.name());
        label(elements, &info, 174.0);
    }

    fn label(&self, widget: Widget) -> String {
        let on_off = |on: bool| tr(if on { "options.on" } else { "options.off" });
        let s = &self.buttons;
        match widget {
            Widget::Done => tr("gui.done").to_owned(),
            Widget::Cancel => tr("gui.cancel").to_owned(),
            Widget::Save => tr("structure_block.button.save").to_owned(),
            Widget::Load => tr("structure_block.button.load").to_owned(),
            Widget::Detect => tr("structure_block.button.detect_size").to_owned(),
            Widget::Mode => tr(&format!("structure_block.mode.{}", s.mode.name())).to_owned(),
            Widget::IncludeEntities => on_off(!s.ignore_entities).to_owned(),
            Widget::Strict => on_off(s.strict).to_owned(),
            Widget::ShowAir => on_off(s.show_air).to_owned(),
            Widget::ShowBoundingBox => on_off(s.show_bounding_box).to_owned(),
            Widget::Mirror => tr(s.mirror.symbol_key()).to_owned(),
            Widget::Rotation(rotation) => match rotation {
                Rotation::None => "0",
                Rotation::Clockwise90 => "90",
                Rotation::Clockwise180 => "180",
                Rotation::Counterclockwise90 => "270",
            }
            .to_owned(),
            Widget::Field(_) => String::new(),
        }
    }
}

/// This frame's mouse input to the screen.
#[derive(Clone, Copy, Default)]
pub struct ScreenInput {
    /// The left button went down.
    pub clicked: bool,
    pub shift: bool,
    pub alt: bool,
    /// The wheel's vertical delta.
    pub scroll: f32,
}

fn tr(key: &str) -> &str {
    translate(key).unwrap_or(key)
}

/// `EditBox.getInnerWidth`, in pixels.
fn inner_width(field: Field, gs: f32) -> f32 {
    (field.rect(0.0)[2] - 8.0) * gs
}

/// `Screen.isValidCharacterForName`; `cursor` is a byte offset into the
/// ASCII-only name.
fn valid_name_char(name: &str, c: char, cursor: usize) -> bool {
    let colon = name.find(':');
    let slash = name.find('/');
    match c {
        ':' => slash.is_none_or(|slash| cursor <= slash) && colon.is_none(),
        '/' => colon.is_none_or(|colon| cursor > colon),
        _ => matches!(c, '_' | '-' | 'a'..='z' | '0'..='9' | '.'),
    }
}

/// `DecimalFormat("0.0###")` in the root locale.
fn format_integrity(value: f32) -> String {
    let value = f64::from(value);
    if value.is_nan() {
        return "NaN".to_owned();
    }
    if value.is_infinite() {
        return if value > 0.0 { "∞" } else { "-∞" }.to_owned();
    }
    let mut s = format!("{value:.4}");
    while s.ends_with('0') && !s.ends_with(".0") {
        s.pop();
    }
    s
}

/// `Integer.parseInt`, 0 when it fails.
fn parse_coordinate(value: &str) -> i32 {
    value.parse().unwrap_or(0)
}

/// `Long.valueOf`, 0 when it fails.
fn parse_seed(value: &str) -> i64 {
    value.parse().unwrap_or(0)
}

/// `Float.valueOf`, 1 when it fails: surrounding control characters and
/// spaces are trimmed, and a trailing type suffix is allowed.
fn parse_integrity(value: &str) -> f32 {
    let value = value.trim_matches(|c: char| c <= ' ');
    let digits = value.strip_suffix(['f', 'F', 'd', 'D']).unwrap_or(value);
    let unsigned = digits.trim_start_matches(['+', '-']);
    match unsigned {
        "Infinity" | "NaN" if value == digits => {
            let negative = digits.starts_with('-');
            match (unsigned, negative) {
                ("NaN", _) => f32::NAN,
                (_, true) => f32::NEG_INFINITY,
                _ => f32::INFINITY,
            }
        }
        _ if (unsigned.starts_with("0x") || unsigned.starts_with("0X"))
            && digits.len() - unsigned.len() <= 1 =>
        {
            parse_hex_float(digits).unwrap_or(1.0)
        }
        _ if unsigned.starts_with(|c: char| c.is_ascii_digit() || c == '.')
            && digits.len() - unsigned.len() <= 1 =>
        {
            digits.parse().unwrap_or(1.0)
        }
        _ => 1.0,
    }
}

/// A Java hexadecimal floating-point literal (`0x1.8p3`), rounded to the
/// nearest float with ties to even, as `Float.valueOf` does.
fn parse_hex_float(value: &str) -> Option<f32> {
    const EXPONENT_LIMIT: i64 = 1 << 20;
    let (negative, value) = match value.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, value.strip_prefix('+').unwrap_or(value)),
    };
    let value = value
        .strip_prefix("0x")
        .or_else(|| value.strip_prefix("0X"))?;
    let (mantissa, exponent) = value.split_once(['p', 'P'])?;
    let exponent_digits = exponent.strip_prefix(['+', '-']).unwrap_or(exponent);
    if exponent_digits.is_empty() || !exponent_digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let magnitude = exponent_digits.bytes().fold(0i64, |acc, b| {
        acc.saturating_mul(10)
            .saturating_add(i64::from(b - b'0'))
            .min(EXPONENT_LIMIT)
    });
    let mut exp = if exponent.starts_with('-') {
        -magnitude
    } else {
        magnitude
    };
    let (int, frac) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    if int.is_empty() && frac.is_empty() {
        return None;
    }
    let mut bits = 0u64;
    let mut sticky = false;
    for (i, c) in int.chars().chain(frac.chars()).enumerate() {
        let digit = u64::from(c.to_digit(16)?);
        let fractional = i >= int.len();
        if bits >> 60 == 0 {
            bits = bits << 4 | digit;
            exp -= if fractional { 4 } else { 0 };
        } else {
            sticky |= digit != 0;
            exp += if fractional { 0 } else { 4 };
        }
    }
    let sign = if negative { -1.0 } else { 1.0 };
    if bits == 0 {
        return Some(sign * 0.0);
    }
    let zeros = bits.leading_zeros();
    let top = exp - i64::from(zeros) + 63;
    if top > 127 {
        return Some(sign * f32::INFINITY);
    }
    let precision = if top >= -126 { 24 } else { top + 150 };
    if precision < 0 {
        return Some(sign * 0.0);
    }
    let wide = u128::from(bits << zeros) << 64;
    let shift = 128 - precision as u32;
    let (kept, rest) = if shift == 128 {
        (0, wide)
    } else {
        (wide >> shift, wide & ((1 << shift) - 1))
    };
    let half = 1u128 << (shift - 1);
    let round_up = rest > half || rest == half && (sticky || kept & 1 == 1);
    let kept = (kept + u128::from(round_up)) as f64;
    Some(sign * (kept * 2f64.powi((top - precision + 1) as i32)) as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn name_characters_follow_the_identifier_rules() {
        assert!(valid_name_char("", 'a', 0));
        assert!(!valid_name_char("", 'A', 0));
        assert!(!valid_name_char("", ' ', 0));
        assert!(valid_name_char("abc", ':', 3));
        assert!(!valid_name_char("a:b", ':', 3));
        assert!(!valid_name_char("a/b", ':', 3));
        assert!(valid_name_char("a/b", ':', 1));
        assert!(valid_name_char("a:b", '/', 3));
        assert!(!valid_name_char("a:b", '/', 1));
        assert!(valid_name_char("ab", '/', 0));
    }

    #[test]
    fn integrity_is_shown_with_one_to_four_decimals() {
        assert_eq!(format_integrity(1.0), "1.0");
        assert_eq!(format_integrity(0.25), "0.25");
        assert_eq!(format_integrity(0.1), "0.1");
        assert_eq!(format_integrity(0.123_456), "0.1235");
        assert_eq!(format_integrity(-0.0), "-0.0");
    }

    #[test]
    fn integrity_takes_hexadecimal_floats() {
        assert_eq!(parse_integrity("0x1p3"), 8.0);
        assert_eq!(parse_integrity(" 0x1.8p1f"), 3.0);
        assert_eq!(parse_integrity("-0X.8P0"), -0.5);
        assert_eq!(parse_integrity("0x1p-149").to_bits(), 1);
        assert_eq!(parse_integrity("0x1p-150"), 0.0);
        assert_eq!(parse_integrity("0x1.000001p-150").to_bits(), 1);
        assert_eq!(parse_integrity("0x1.fffffep127"), f32::MAX);
        assert_eq!(parse_integrity("0x1.ffffffp127"), f32::INFINITY);
        assert_eq!(parse_integrity("0x1.000001p0"), 1.0);
        assert_eq!(parse_integrity("0x1.000003p0"), 1.0 + 2.0 * f32::EPSILON);
        assert_eq!(parse_integrity("0x1p"), 1.0);
        assert_eq!(parse_integrity("0xp1"), 1.0);
        assert_eq!(parse_integrity("0x2"), 1.0);
    }

    #[test]
    fn unparsable_fields_fall_back_like_vanilla() {
        assert_eq!(parse_coordinate("+12"), 12);
        assert_eq!(parse_coordinate("1.5"), 0);
        assert_eq!(parse_seed("-300"), -300);
        assert_eq!(parse_seed("x"), 0);
        assert_eq!(parse_integrity(" 0.5f "), 0.5);
        assert_eq!(parse_integrity("-Infinity"), f32::NEG_INFINITY);
        assert!(parse_integrity("NaN").is_nan());
        assert_eq!(parse_integrity("inf"), 1.0);
        assert_eq!(parse_integrity("Infinityf"), 1.0);
        assert_eq!(parse_integrity(""), 1.0);
        assert_eq!(parse_integrity(".5"), 0.5);
    }

    fn open(mode: StructureMode) -> StructureBlockEditState {
        let structure = StructureBlock {
            mode,
            ..StructureBlock::from_nbt(&Default::default())
        };
        StructureBlockEditState::new(BlockPos::new(1, 2, 3), structure, 1.0, &|s| {
            6.0 * s.len() as f32
        })
    }

    #[test]
    fn the_mode_button_cycles_and_reaches_data_only_with_alt() {
        let mut screen = open(StructureMode::Corner);
        screen.press(Widget::Mode, false, false);
        assert_eq!(screen.structure.mode, StructureMode::Save);
        screen.press(Widget::Mode, true, false);
        assert_eq!(screen.structure.mode, StructureMode::Corner);
        screen.press(Widget::Mode, false, true);
        assert_eq!(screen.structure.mode, StructureMode::Data);
        let mut data = open(StructureMode::Data);
        data.press(Widget::Mode, false, false);
        assert_eq!(data.structure.mode, StructureMode::Save);
    }

    #[test]
    fn cancel_puts_the_toggles_back() {
        let mut screen = open(StructureMode::Load);
        screen.press(Widget::Rotation(Rotation::Clockwise180), false, false);
        screen.press(Widget::Mirror, false, false);
        screen.press(Widget::Mode, false, false);
        assert_eq!(
            screen.press(Widget::Cancel, false, false),
            Some(Close::Cancel)
        );
        assert_eq!(screen.structure.mode, StructureMode::Load);
        assert_eq!(screen.structure.rotation, Rotation::None);
        assert_eq!(screen.structure.mirror, Mirror::None);
    }

    #[test]
    fn tab_skips_hidden_and_inactive_widgets() {
        let mut screen = open(StructureMode::Load);
        screen.focus = Widget::Mirror;
        screen.step_focus(false);
        assert_eq!(screen.focus, Widget::ShowBoundingBox);
        screen.step_focus(false);
        assert_eq!(screen.focus, Widget::Rotation(Rotation::Clockwise90));
        screen.focus = Widget::Field(Field::Seed);
        screen.step_focus(false);
        assert_eq!(screen.focus, Widget::Done);
        screen.step_focus(true);
        assert_eq!(screen.focus, Widget::Field(Field::Seed));
    }

    #[test]
    fn the_packet_carries_the_fields_as_typed() {
        let mut screen = open(StructureMode::Save);
        let set = |screen: &mut StructureBlockEditState, field: Field, value: &str| {
            screen.fields[field as usize].set_value(value, 1000.0, &|s| s.len() as f32);
        };
        set(&mut screen, Field::Name, "minecraft:house");
        set(&mut screen, Field::PosX, "-3");
        set(&mut screen, Field::SizeZ, "300");
        set(&mut screen, Field::Seed, "oops");
        let packet = screen.packet(StructureUpdateType::SaveArea);
        assert_eq!(packet.name, "minecraft:house");
        assert_eq!(packet.offset, [-3, 1, 0]);
        assert_eq!(packet.size[2], 300_i32 as i8);
        assert_eq!(packet.seed, 0);
        assert_eq!(packet.mode, 0);
    }
}
