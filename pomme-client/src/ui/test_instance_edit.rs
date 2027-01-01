//! Vanilla `TestInstanceBlockEditScreen`.

use glam::IVec3;
use pomme_protocol::serverbound::{TestInstanceAction, TestInstanceUpdate};
use pomme_registry::Identifier;
use pomme_registry::identifier::valid_chars;
use winit::keyboard::KeyCode;

use crate::chat_component::Component;
use crate::lang::translate;
use crate::position::BlockPos;
use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::chat::wrap_spans;
use crate::ui::common::{
    FONT_SIZE, WHITE, gui_half_width, hit_test, push_button, push_edit_box, push_text_field_box,
    rgb,
};
use crate::ui::container::push_transparent_background;
use crate::ui::focus_nav::{Direction, arrow_target};
use crate::ui::menu::helpers::{focus_cursor, push_scrollbar};
use crate::ui::structure_block_edit::ScreenInput;
use crate::ui::text::{TextSpan, format_component_spans};
use crate::ui::text_edit::{SystemClipboard, TextFieldState, TextInputEvent};
use crate::world::structure_block::Rotation;
use crate::world::test_instance::TestInstance;

const LABEL: [f32; 4] = rgb(0xA0A0A0);
const RED: [f32; 4] = rgb(0xFF5555);
const WIDTH: f32 = 316.0;
/// The info widget's height, inner padding and line height.
const INFO_HEIGHT: f32 = 72.0;
const INFO_PADDING: f32 = 4.0;
const LINE_HEIGHT: f32 = 9.0;
const SCROLLBAR_WIDTH: f32 = 6.0;
const SCROLLER_MIN_HEIGHT: f32 = 32.0;

/// The screen's children, in the order they were added (the tab order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Widget {
    Id,
    Info,
    SizeX,
    SizeY,
    SizeZ,
    Rotation,
    IncludeEntities,
    Reset,
    Save,
    Run,
    Done,
    Cancel,
}

impl Widget {
    const ALL: [Self; 12] = [
        Self::Id,
        Self::Info,
        Self::SizeX,
        Self::SizeY,
        Self::SizeZ,
        Self::Rotation,
        Self::IncludeEntities,
        Self::Reset,
        Self::Save,
        Self::Run,
        Self::Done,
        Self::Cancel,
    ];

    /// Bounds in GUI units, from the screen's horizontal middle.
    fn rect(self, mid: f32) -> [f32; 4] {
        let left = mid - WIDTH / 2.0;
        // `widgetX` and `widgetSize`: `count` widgets spread over the width.
        let spread = |index: usize, count: usize, y| {
            let size = (WIDTH - (count - 1) as f32 * 8.0) / count as f32;
            let x = (left + index as f32 * (8.0 + size)).trunc();
            [x, y, size.trunc(), 20.0]
        };
        match self {
            Self::Id => [left, 40.0, WIDTH, 20.0],
            Self::Info => [left, 70.0, WIDTH, INFO_HEIGHT],
            Self::SizeX => spread(0, 5, 160.0),
            Self::SizeY => spread(1, 5, 160.0),
            Self::SizeZ => spread(2, 5, 160.0),
            Self::Rotation => spread(3, 5, 160.0),
            Self::IncludeEntities => spread(4, 5, 160.0),
            Self::Reset => spread(0, 2, 185.0),
            Self::Save => spread(1, 2, 185.0),
            Self::Run => spread(0, 3, 210.0),
            Self::Done => spread(1, 3, 210.0),
            Self::Cancel => spread(2, 3, 210.0),
        }
    }

    /// The index of an `EditBox`'s field.
    fn field(self) -> Option<usize> {
        match self {
            Self::Id => Some(0),
            Self::SizeX => Some(1),
            Self::SizeY => Some(2),
            Self::SizeZ => Some(3),
            _ => None,
        }
    }
}

pub struct TestInstanceEditState {
    pub pos: BlockPos,
    fields: [TextFieldState; 4],
    rotation: Rotation,
    include_entities: bool,
    /// The info widget's message and how far it is scrolled, in GUI units.
    info: Vec<TextSpan>,
    scroll: f32,
    /// How far the last drawn message could scroll.
    max_scroll: f32,
    /// Where on the scroller a drag holds it.
    dragging: Option<f32>,
    focus: Option<Widget>,
    /// The packets the screen's actions owe the server.
    pub outbox: Vec<TestInstanceUpdate>,
    /// A button was pressed: `AbstractButton.playDownSound` is due.
    pub click_sound: bool,
}

/// A press or a key that closes the screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Closed;

impl TestInstanceEditState {
    /// `init`; `rotation` is the block entity's `getRotation`, and `width` is
    /// `Font.width` in pixels at `gs`.
    pub fn new(
        pos: BlockPos,
        test: &TestInstance,
        rotation: Rotation,
        gs: f32,
        width: &dyn Fn(&str) -> f32,
    ) -> Self {
        let id = test
            .test
            .as_ref()
            .map(|id| format!("{}:{}", id.namespace(), id.path()))
            .unwrap_or_default();
        let fields = [128, 15, 15, 15].map(TextFieldState::new);
        let mut screen = Self {
            pos,
            fields,
            rotation,
            include_entities: !test.ignore_entities,
            info: Vec::new(),
            scroll: 0.0,
            max_scroll: 0.0,
            dragging: None,
            focus: None,
            outbox: Vec::new(),
            click_sound: false,
        };
        screen.set_field(Widget::Id, &id, gs, width);
        screen.set_size(test.size.to_array(), gs, width);
        screen.update_test_info(TestInstanceAction::Init);
        screen
    }

    fn set_field(&mut self, widget: Widget, value: &str, gs: f32, width: &dyn Fn(&str) -> f32) {
        if let Some(field) = widget.field() {
            self.fields[field].set_value(value, inner_width(widget, gs), width);
        }
    }

    fn set_size(&mut self, size: [i32; 3], gs: f32, width: &dyn Fn(&str) -> f32) {
        for (widget, axis) in [Widget::SizeX, Widget::SizeY, Widget::SizeZ]
            .into_iter()
            .zip(size)
        {
            self.set_field(widget, &axis.to_string(), gs, width);
        }
    }

    /// `Identifier.tryParse` of the id field, which takes an empty one.
    fn test_id(&self) -> Option<String> {
        let id = Identifier::new(self.fields[0].value());
        (valid_chars(id.namespace(), false) && valid_chars(id.path(), true))
            .then(|| format!("{}:{}", id.namespace(), id.path()))
    }

    /// `sendToServer`.
    fn send(&mut self, action: TestInstanceAction) {
        let size = IVec3::from_array([1, 2, 3].map(|i| parse_size(self.fields[i].value())));
        self.outbox.push(TestInstanceUpdate {
            pos: (self.pos.x, self.pos.y, self.pos.z),
            action,
            test: self.test_id(),
            size: size.to_array(),
            rotation: self.rotation as u32,
            ignore_entities: !self.include_entities,
        });
    }

    fn update_test_info(&mut self, action: TestInstanceAction) {
        self.send(action);
        if self.test_id().is_none() {
            let text = tr("test_instance.description.invalid_id").to_owned();
            self.info = vec![TextSpan::new(text, RED)];
        }
    }

    /// `setStatus`: the server's description under the block's last error,
    /// and the size of the test's structure.
    pub fn set_status(
        &mut self,
        status: &Component,
        size: Option<[i32; 3]>,
        error: Option<&Component>,
        gs: f32,
        width: &dyn Fn(&str) -> f32,
    ) {
        let mut info = Vec::new();
        if let Some(error) = error {
            let error = format_component_spans(error, RED);
            let failed = tr("test_instance.description.failed");
            let (before, after) = failed.split_once("%s").unwrap_or((failed, ""));
            info.push(TextSpan::new(before.to_owned(), WHITE));
            info.extend(error);
            info.push(TextSpan::new(format!("{after}\n\n"), WHITE));
        }
        info.extend(format_component_spans(status, WHITE));
        self.info = info;
        if let Some(size) = size {
            self.set_size(size, gs, width);
        }
    }

    /// `AbstractWidget.isActive`; `updateSaveState` holds Save back.
    fn active(&self, widget: Widget) -> bool {
        widget != Widget::Save || self.rotation == Rotation::None && self.test_id().is_some()
    }

    /// A widget's `onPress`; `delta` cycles a `CycleButton`.
    fn press(&mut self, widget: Widget, delta: i32) -> Option<Closed> {
        let action = match widget {
            Widget::Reset => Some(TestInstanceAction::Reset),
            Widget::Save => Some(TestInstanceAction::Save),
            Widget::Run => Some(TestInstanceAction::Run),
            Widget::Done => Some(TestInstanceAction::Set),
            Widget::Cancel => None,
            Widget::Rotation => {
                let step = Rotation::ALL[delta.rem_euclid(Rotation::ALL.len() as i32) as usize];
                self.rotation = self.rotation.rotated(step);
                return None;
            }
            Widget::IncludeEntities => {
                self.include_entities = !self.include_entities;
                return None;
            }
            Widget::Id | Widget::Info | Widget::SizeX | Widget::SizeY | Widget::SizeZ => {
                return None;
            }
        };
        if let Some(action) = action {
            self.send(action);
        }
        Some(Closed)
    }

    /// `Screen.keyPressed` and `charTyped`, through the focused widget.
    pub fn handle_text_input(
        &mut self,
        events: &[TextInputEvent],
        screen: [f32; 2],
        gs: f32,
        width: &dyn Fn(&str) -> f32,
    ) -> Option<Closed> {
        for event in events {
            let key = match event {
                TextInputEvent::Key { code, mods } => Some((*code, mods.shift)),
                _ => None,
            };
            if let Some((KeyCode::Tab, shift)) = key {
                self.step_focus(shift);
                continue;
            }
            // The focused widget takes its own arrows first.
            if let Some(direction) = key.and_then(|(code, _)| Direction::of_key(code))
                && !self.takes_arrow(direction)
            {
                self.step_focus_towards(direction, screen, gs);
                continue;
            }
            let Some(focus) = self.focus else {
                continue;
            };
            if let Some(field) = focus.field() {
                let before = self.fields[field].value().to_owned();
                self.fields[field].handle(
                    event,
                    &mut SystemClipboard,
                    inner_width(focus, gs),
                    width,
                );
                if focus == Widget::Id && before != self.fields[field].value() {
                    self.update_test_info(TestInstanceAction::Query);
                }
                continue;
            }
            match key {
                Some((KeyCode::ArrowUp, _)) if focus == Widget::Info => {
                    self.scroll = (self.scroll - LINE_HEIGHT).max(0.0);
                }
                Some((KeyCode::ArrowDown, _)) if focus == Widget::Info => {
                    self.scroll = (self.scroll + LINE_HEIGHT).min(self.max_scroll);
                }
                Some((KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space, shift))
                    if focus != Widget::Info && self.active(focus) =>
                {
                    self.click_sound = true;
                    if let Some(closed) = self.press(focus, if shift { -1 } else { 1 }) {
                        return Some(closed);
                    }
                }
                _ => {}
            }
        }
        None
    }

    fn step_focus(&mut self, reverse: bool) {
        let n = Widget::ALL.len();
        let current = self
            .focus
            .and_then(|focus| Widget::ALL.iter().position(|&w| w == focus))
            .unwrap_or(if reverse { 0 } else { n - 1 });
        let next = (1..=n)
            .map(|step| {
                let step = if reverse { n - step } else { step };
                Widget::ALL[(current + step) % n]
            })
            .find(|&widget| self.active(widget));
        if let Some(next) = next {
            self.set_focus(next);
        }
    }

    /// Whether the focused widget uses up the arrow: an `EditBox` moves its
    /// cursor sideways, the info widget scrolls while it can.
    fn takes_arrow(&self, direction: Direction) -> bool {
        match (self.focus, direction) {
            (Some(Widget::Info), Direction::Up) => self.scroll > 0.0,
            (Some(Widget::Info), Direction::Down) => self.scroll < self.max_scroll,
            (Some(widget), Direction::Left | Direction::Right) => widget.field().is_some(),
            _ => false,
        }
    }

    /// `screen` is its size in GUI units.
    fn step_focus_towards(&mut self, direction: Direction, screen: [f32; 2], gs: f32) {
        let mid = gui_half_width(screen[0] * gs, gs) / gs;
        let rects = Widget::ALL.map(|widget| widget.rect(mid).map(|v| v as i32));
        let focused = self
            .focus
            .and_then(|focus| Widget::ALL.iter().position(|&w| w == focus));
        let next = arrow_target(
            &rects,
            focused,
            screen.map(|v| v.ceil() as i32),
            direction,
            |index| self.active(Widget::ALL[index]),
        );
        if let Some(next) = next {
            self.set_focus(Widget::ALL[next]);
        }
    }

    fn set_focus(&mut self, widget: Widget) {
        self.focus = Some(widget);
        if let Some(field) = widget.field() {
            self.fields[field].set_focused(true);
        }
    }

    /// Takes this frame's mouse input, then draws the screen. `width` is
    /// `Font.width` in pixels at `gs`, `spans_width` the same for styled
    /// runs at scale 1.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        screen_w: f32,
        screen_h: f32,
        gs: f32,
        cursor: (f32, f32),
        input: ScreenInput,
        held: bool,
        width: &dyn Fn(&str) -> f32,
        spans_width: &dyn Fn(&[TextSpan]) -> f32,
    ) -> Option<Closed> {
        let mid = gui_half_width(screen_w, gs) / gs;
        let lines = wrap_spans(&self.info, WIDTH - 2.0 * INFO_PADDING, spans_width);
        let content = lines.len() as f32 * LINE_HEIGHT + 2.0 * INFO_PADDING;
        let max_scroll = (content - INFO_HEIGHT).max(0.0);
        let scroller = (INFO_HEIGHT * INFO_HEIGHT / content)
            .trunc()
            .clamp(SCROLLER_MIN_HEIGHT, INFO_HEIGHT - 8.0);
        let [info_x, info_y, info_w, info_h] = Widget::Info.rect(mid);
        let gui_cursor = (cursor.0 / gs, cursor.1 / gs);
        let over_scrollbar = max_scroll > 0.0
            && hit_test(
                gui_cursor,
                [info_x + info_w, info_y, SCROLLBAR_WIDTH, info_h],
            );
        let hovered = Widget::ALL.into_iter().find(|&widget| {
            self.active(widget) && hit_test(cursor, widget.rect(mid).map(|v| v * gs))
        });
        let hovered = if over_scrollbar {
            Some(Widget::Info)
        } else {
            hovered
        };

        if input.clicked
            && let Some(widget) = hovered
        {
            self.set_focus(widget);
            if let Some(field) = widget.field() {
                let state = &mut self.fields[field];
                let inner = inner_width(widget, gs);
                let rel_x = cursor.0 - (widget.rect(mid)[0] + 4.0) * gs;
                let at = state.pos_from_click(rel_x, inner, width);
                state.on_click(at, input.shift, inner, width);
            } else if over_scrollbar {
                self.dragging = Some(gui_cursor.1);
            } else if widget != Widget::Info {
                self.click_sound = true;
                let delta = if input.shift { -1 } else { 1 };
                if let Some(closed) = self.press(widget, delta) {
                    return Some(closed);
                }
            }
        }
        if let Some(last) = self.dragging {
            if held {
                let y = gui_cursor.1;
                let drag_scale = (max_scroll / (INFO_HEIGHT - scroller)).max(1.0);
                self.scroll = if y < info_y {
                    0.0
                } else if y > info_y + info_h {
                    max_scroll
                } else {
                    self.scroll + (y - last) * drag_scale
                };
                self.dragging = Some(y);
            } else {
                self.dragging = None;
            }
        }
        if input.scroll != 0.0 {
            match hovered {
                Some(Widget::Info) => self.scroll -= input.scroll * LINE_HEIGHT,
                Some(widget @ (Widget::Rotation | Widget::IncludeEntities)) => {
                    self.press(widget, if input.scroll > 0.0 { -1 } else { 1 });
                }
                _ => {}
            }
        }
        self.max_scroll = max_scroll;
        self.scroll = self.scroll.clamp(0.0, max_scroll);

        push_transparent_background(elements, screen_w, screen_h);
        let fs = FONT_SIZE * gs;
        for widget in Widget::ALL {
            let [x, y, w, h] = widget.rect(mid).map(|v| v * gs);
            let focused = self.focus == Some(widget);
            if let Some(field) = widget.field() {
                let text_width = |s: &str, _| width(s);
                push_edit_box(
                    elements,
                    widget.rect(mid),
                    gs,
                    &self.fields[field],
                    focused,
                    &text_width,
                );
            } else if widget == Widget::Info {
                push_text_field_box(elements, [x, y, w, h], gs, focused);
            } else {
                let at = focus_cursor(focused, hovered == Some(widget), x, y, w, h, cursor);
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
        }

        elements.push(MenuElement::ScissorPush {
            x: (info_x + 1.0) * gs,
            y: (info_y + 1.0) * gs,
            w: (info_w - 2.0) * gs,
            h: (info_h - 2.0) * gs,
        });
        for (i, spans) in lines.into_iter().enumerate() {
            elements.push(MenuElement::McText {
                x: (info_x + INFO_PADDING) * gs,
                y: (info_y + INFO_PADDING + i as f32 * LINE_HEIGHT - self.scroll.floor()) * gs,
                spans,
                scale: fs,
                centered: false,
                shadow: true,
            });
        }
        elements.push(MenuElement::ScissorPop);
        if max_scroll > 0.0 {
            push_scrollbar(
                elements,
                (info_x + info_w) * gs,
                info_y * gs,
                info_h * gs,
                content * gs,
                self.scroll * gs,
                gs,
                SCROLLER_MIN_HEIGHT * gs,
            );
        }

        let mut text = |s: &str, x: f32, y: f32, color, centered| {
            elements.push(MenuElement::Text {
                x: x * gs,
                y: y * gs,
                text: s.to_owned(),
                scale: fs,
                color,
                centered,
            });
        };
        let left = mid - WIDTH / 2.0;
        text(
            tr("block.minecraft.test_instance_block"),
            mid,
            10.0,
            WHITE,
            true,
        );
        text(tr("test_instance_block.test_id"), left, 30.0, LABEL, false);
        for (key, x) in [
            ("test_instance_block.size", left),
            (
                "test_instance_block.rotation",
                Widget::Rotation.rect(mid)[0],
            ),
            (
                "test_instance_block.entities",
                Widget::IncludeEntities.rect(mid)[0],
            ),
        ] {
            text(tr(key), x, 150.0, LABEL, false);
        }
        None
    }

    fn label(&self, widget: Widget) -> String {
        let key = match widget {
            Widget::Rotation => return self.rotation.degrees().to_owned(),
            Widget::IncludeEntities if self.include_entities => "options.on",
            Widget::IncludeEntities => "options.off",
            Widget::Reset => "test_instance.action.reset",
            Widget::Save => "test_instance.action.save",
            Widget::Run => "test_instance.action.run",
            Widget::Done => "gui.done",
            Widget::Cancel => "gui.cancel",
            Widget::Id | Widget::Info | Widget::SizeX | Widget::SizeY | Widget::SizeZ => {
                return String::new();
            }
        };
        tr(key).to_owned()
    }
}

fn tr(key: &str) -> &str {
    translate(key).unwrap_or(key)
}

/// `EditBox.getInnerWidth`, in pixels.
fn inner_width(widget: Widget, gs: f32) -> f32 {
    (widget.rect(0.0)[2] - 8.0) * gs
}

/// `parseSize`.
fn parse_size(value: &str) -> i32 {
    value.parse().map_or(1, |size: i32| size.clamp(1, 48))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text_edit::KeyMods;

    fn measure(s: &str) -> f32 {
        6.0 * s.len() as f32
    }

    fn open(test: TestInstance, rotation: Rotation) -> TestInstanceEditState {
        TestInstanceEditState::new(BlockPos::new(1, 2, 3), &test, rotation, 1.0, &measure)
    }

    #[test]
    fn opening_asks_for_the_test_with_clamped_sizes() {
        let test = TestInstance {
            test: Some(Identifier::new("always_pass")),
            size: IVec3::new(0, 5, 300),
            ..TestInstance::default()
        };
        let screen = open(test, Rotation::None);
        let sent = &screen.outbox[0];
        assert_eq!(sent.action, TestInstanceAction::Init);
        assert_eq!(sent.test.as_deref(), Some("minecraft:always_pass"));
        assert_eq!(sent.size, [1, 5, 48]);
        assert!(!sent.ignore_entities);
    }

    #[test]
    fn save_needs_no_rotation_and_a_valid_id() {
        let mut screen = open(TestInstance::default(), Rotation::None);
        assert!(screen.active(Widget::Save));
        assert_eq!(screen.outbox[0].test.as_deref(), Some("minecraft:"));
        screen.press(Widget::Rotation, 1);
        assert!(!screen.active(Widget::Save));
        screen.press(Widget::Rotation, -1);
        screen.fields[0].set_value("No Such", 1000.0, &measure);
        assert!(!screen.active(Widget::Save));
    }

    #[test]
    fn a_status_follows_the_last_error_and_sets_the_size() {
        let mut screen = open(TestInstance::default(), Rotation::None);
        let error = Component::text("boom");
        let status = Component::text("Type: x");
        screen.set_status(&status, Some([4, 5, 6]), Some(&error), 1.0, &measure);
        let shown: String = screen.info.iter().map(|span| span.text.as_str()).collect();
        assert!(shown.contains("\n\nType: x"));
        assert_eq!(screen.fields[3].value(), "6");
    }

    fn arrow(screen: &mut TestInstanceEditState, code: KeyCode) -> Option<Widget> {
        let key = TextInputEvent::Key {
            code,
            mods: KeyMods {
                shift: false,
                ctrl: false,
                alt: false,
                super_key: false,
            },
        };
        screen.handle_text_input(&[key], [640.0, 360.0], 1.0, &measure);
        screen.focus
    }

    #[test]
    fn arrows_move_the_focus_unless_the_widget_takes_them() {
        let mut screen = open(TestInstance::default(), Rotation::None);
        assert_eq!(arrow(&mut screen, KeyCode::ArrowDown), Some(Widget::Id));
        assert_eq!(arrow(&mut screen, KeyCode::ArrowRight), Some(Widget::Id));
        assert_eq!(arrow(&mut screen, KeyCode::ArrowDown), Some(Widget::Info));
        screen.max_scroll = LINE_HEIGHT;
        assert_eq!(arrow(&mut screen, KeyCode::ArrowDown), Some(Widget::Info));
        assert_eq!(arrow(&mut screen, KeyCode::ArrowDown), Some(Widget::SizeX));
        screen.set_focus(Widget::Save);
        assert_eq!(arrow(&mut screen, KeyCode::ArrowUp), Some(Widget::SizeZ));
        screen.set_focus(Widget::Run);
        assert_eq!(arrow(&mut screen, KeyCode::ArrowRight), Some(Widget::Done));
    }

    #[test]
    fn only_cancel_closes_without_telling_the_server() {
        let mut screen = open(TestInstance::default(), Rotation::None);
        screen.outbox.clear();
        assert_eq!(screen.press(Widget::Cancel, 1), Some(Closed));
        assert!(screen.outbox.is_empty());
        assert_eq!(screen.press(Widget::Done, 1), Some(Closed));
        assert_eq!(screen.outbox[0].action, TestInstanceAction::Set);
    }
}
