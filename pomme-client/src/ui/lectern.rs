//! The lectern screen (vanilla `LecternScreen`, a `BookViewScreen`, and
//! `LecternMenu`): the held book's page at the server's page number, which
//! menu data value 0 carries and menu buttons turn.

use pomme_item::ItemStack;
use pomme_item::components::{WritableBookContent, WrittenBookContent};
use pomme_text::{ClickEvent, Component};

use super::chat::wrap_spans;
use super::common::{FONT_SIZE, gui_half_width, gui_size, hit_test, push_button};
use super::container::{ContainerResult, push_transparent_background};
use super::text::{TextSpan, format_component_spans};
use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};

/// `BookViewScreen.TEXT_WIDTH`, `TEXT_HEIGHT` and the line height.
const TEXT_WIDTH: f32 = 114.0;
const TEXT_HEIGHT: f32 = 128.0;
const LINE_HEIGHT: f32 = 9.0;
/// `BookViewScreen.IMAGE_WIDTH` and `BACKGROUND_TEXTURE_WIDTH`.
const IMAGE_WIDTH: f32 = 192.0;
const IMAGE_HEIGHT: f32 = 192.0;
const BACKGROUND_TEXTURE_SIZE: f32 = 256.0;
/// `BookViewScreen.backgroundTop`.
const BACKGROUND_TOP: f32 = 2.0;
/// `BookViewScreen.PAGE_TEXT_X_OFFSET` and `PAGE_TEXT_Y_OFFSET`.
const PAGE_TEXT_OFFSET: (f32, f32) = (36.0, 30.0);
/// `BookViewScreen.PAGE_INDICATOR_X_OFFSET` and `PAGE_INDICATOR_TEXT_Y_OFFSET`.
const PAGE_INDICATOR_OFFSET: (f32, f32) = (148.0, 16.0);
/// `BookViewScreen.PAGE_BUTTON_Y`, `PAGE_BACK_BUTTON_X` and
/// `PAGE_FORWARD_BUTTON_X`, then `PageButton`'s size.
const PAGE_BUTTON_Y: f32 = 157.0;
const PAGE_BACK_BUTTON_X: f32 = 43.0;
const PAGE_FORWARD_BUTTON_X: f32 = 116.0;
const PAGE_BUTTON_SIZE: (f32, f32) = (23.0, 13.0);
/// `LecternScreen.MENU_BUTTON_MARGIN` and `MENU_BUTTON_SIZE`, and the
/// buttons' height.
const MENU_BUTTON_MARGIN: f32 = 4.0;
const MENU_BUTTON_WIDTH: f32 = 98.0;
const BUTTON_HEIGHT: f32 = 20.0;
/// `BookViewScreen.PAGE_TEXT_STYLE`'s colour.
const PAGE_TEXT_COLOR: [f32; 4] = [0.0, 0.0, 0.0, 1.0];

/// `LecternMenu.BUTTON_PREV_PAGE`, `BUTTON_NEXT_PAGE`, `BUTTON_TAKE_BOOK` and
/// `BUTTON_PAGE_JUMP_RANGE_START`.
const BUTTON_PREV_PAGE: u32 = 1;
const BUTTON_NEXT_PAGE: u32 = 2;
const BUTTON_TAKE_BOOK: u32 = 3;
const BUTTON_PAGE_JUMP_RANGE_START: i32 = 100;

/// What the screen reads of its frame's input.
pub struct LecternInput {
    pub left_pressed: bool,
    pub right_pressed: bool,
    pub left_arrow: bool,
    pub right_arrow: bool,
}

/// What the screen did this frame.
pub struct LecternFrame {
    pub container: ContainerResult,
    /// A plain button was clicked, which plays `ui.button.click`.
    pub click_sound: bool,
    /// The click event of the text that was right-clicked, other than a page
    /// change, which the screen resolves itself.
    pub click_event: Option<ClickEvent>,
}

/// `BookViewScreen.BookAccess.fromItem`'s pages, filtered when the account
/// filters text; `None` for a stack that isn't a book.
fn pages_of(book: &ItemStack, filtering: bool) -> Option<Vec<Vec<TextSpan>>> {
    if let Some(written) = book.component::<WrittenBookContent>() {
        return Some(
            written
                .pages
                .iter()
                .map(|page| {
                    page.get(filtering)
                        .component()
                        .map_or_else(Vec::new, |text| page_spans(&text))
                })
                .collect(),
        );
    }
    let writable = book.component::<WritableBookContent>()?;
    Some(
        writable
            .pages
            .iter()
            .map(|page| vec![TextSpan::new(page.get(filtering).clone(), PAGE_TEXT_COLOR)])
            .collect(),
    )
}

/// `ComponentUtils.mergeStyles` with `PAGE_TEXT_STYLE`: black, unless the
/// text has a colour of its own.
fn page_spans(text: &Component) -> Vec<TextSpan> {
    format_component_spans(text, PAGE_TEXT_COLOR)
}

/// `Font.split` of a page: each `\n` starts a line.
fn split_page(spans: &[TextSpan], width: &dyn Fn(&[TextSpan]) -> f32) -> Vec<Vec<TextSpan>> {
    let mut paragraphs: Vec<Vec<TextSpan>> = vec![Vec::new()];
    for span in spans {
        for (i, part) in span.text.split('\n').enumerate() {
            if i > 0 {
                paragraphs.push(Vec::new());
            }
            if !part.is_empty()
                && let Some(paragraph) = paragraphs.last_mut()
            {
                paragraph.push(span.with_text(part.to_owned()));
            }
        }
    }
    paragraphs
        .iter()
        .flat_map(|paragraph| wrap_spans(paragraph, TEXT_WIDTH, width))
        .collect()
}

/// The translation `key` with its `%1$s` and `%2$s` filled.
fn translated(key: &str, args: [&str; 2]) -> String {
    let template = crate::lang::translate(key).unwrap_or(key);
    template.replace("%1$s", args[0]).replace("%2$s", args[1])
}

/// The first span under `x` GUI units into a line's spans, which is what a
/// click on the line lands on.
fn span_at<'a>(
    line: &'a [TextSpan],
    x: f32,
    width: &dyn Fn(&[TextSpan]) -> f32,
) -> Option<&'a TextSpan> {
    let mut start = 0.0;
    for span in line {
        let end = start + width(std::slice::from_ref(span));
        if (start..end).contains(&x) {
            return Some(span);
        }
        start = end;
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub fn build_lectern(
    elements: &mut Vec<MenuElement>,
    screen_w: f32,
    screen_h: f32,
    gs: f32,
    cursor: (f32, f32),
    input: &LecternInput,
    book: &ItemStack,
    menu_page: i16,
    may_build: bool,
    filtering: bool,
    spans_width: &dyn Fn(&[TextSpan], f32) -> f32,
) -> LecternFrame {
    push_transparent_background(elements, screen_w, screen_h);
    let width = |spans: &[TextSpan]| spans_width(spans, FONT_SIZE);
    let pages = pages_of(book, filtering).unwrap_or_default();
    let page_count = pages.len() as i32;
    let page = if page_count == 0 {
        0
    } else {
        i32::from(menu_page).clamp(0, page_count - 1)
    };

    let gui_width = gui_size(screen_w, gs);
    let left = ((gui_width - IMAGE_WIDTH) / 2.0).trunc();
    let top = BACKGROUND_TOP;
    let at = |x: f32, y: f32| (x * gs, y * gs);
    let (bg_x, bg_y) = at(left, top);
    elements.push(MenuElement::Image {
        x: bg_x,
        y: bg_y,
        w: BACKGROUND_TEXTURE_SIZE * gs,
        h: BACKGROUND_TEXTURE_SIZE * gs,
        sprite: SpriteId::Book,
        tint: [1.0; 4],
    });

    let indicator = translated(
        "book.pageIndicator",
        [&(page + 1).to_string(), &page_count.max(1).to_string()],
    );
    let indicator_spans = [TextSpan::new(indicator, PAGE_TEXT_COLOR)];
    let (x, y) = at(
        left + PAGE_INDICATOR_OFFSET.0 - width(&indicator_spans),
        top + PAGE_INDICATOR_OFFSET.1,
    );
    elements.push(MenuElement::McText {
        x,
        y,
        spans: indicator_spans.to_vec(),
        scale: FONT_SIZE * gs,
        centered: false,
        shadow: false,
    });

    let lines = pages
        .get(page.max(0) as usize)
        .map_or_else(Vec::new, |spans| split_page(spans, &width));
    let shown = lines.len().min((TEXT_HEIGHT / LINE_HEIGHT) as usize);
    for (i, line) in lines.iter().take(shown).enumerate() {
        let (x, y) = at(
            left + PAGE_TEXT_OFFSET.0,
            top + PAGE_TEXT_OFFSET.1 + i as f32 * LINE_HEIGHT,
        );
        elements.push(MenuElement::McText {
            x,
            y,
            spans: line.clone(),
            scale: FONT_SIZE * gs,
            centered: false,
            shadow: false,
        });
    }

    let mut button = None;
    let mut pointer = false;
    let mut page_button =
        |elements: &mut Vec<MenuElement>, forward: bool, visible: bool, x: f32, id: u32| {
            if !visible {
                return;
            }
            let rect = [
                (left + x) * gs,
                (top + PAGE_BUTTON_Y) * gs,
                PAGE_BUTTON_SIZE.0 * gs,
                PAGE_BUTTON_SIZE.1 * gs,
            ];
            let hovered = hit_test(cursor, rect);
            let sprite = match (forward, hovered) {
                (true, false) => SpriteId::PageForward,
                (true, true) => SpriteId::PageForwardHighlighted,
                (false, false) => SpriteId::PageBackward,
                (false, true) => SpriteId::PageBackwardHighlighted,
            };
            elements.push(MenuElement::Image {
                x: rect[0],
                y: rect[1],
                w: rect[2],
                h: rect[3],
                sprite,
                tint: [1.0; 4],
            });
            pointer |= hovered;
            if hovered && input.left_pressed {
                button = Some(id);
            }
        };
    page_button(
        elements,
        true,
        page < page_count - 1,
        PAGE_FORWARD_BUTTON_X,
        BUTTON_NEXT_PAGE,
    );
    page_button(
        elements,
        false,
        page > 0,
        PAGE_BACK_BUTTON_X,
        BUTTON_PREV_PAGE,
    );
    // `keyPressed`: the arrows press the page buttons, shown or not.
    if input.left_arrow {
        button = Some(BUTTON_PREV_PAGE);
    } else if input.right_arrow {
        button = Some(BUTTON_NEXT_PAGE);
    }

    // `mouseClicked`: a right click on text with a click event.
    let mut click_event = None;
    if input.right_pressed {
        let line = ((cursor.1 / gs - top - PAGE_TEXT_OFFSET.1) / LINE_HEIGHT).floor();
        if line >= 0.0
            && (line as usize) < shown
            && let Some(span) = span_at(
                &lines[line as usize],
                cursor.0 / gs - left - PAGE_TEXT_OFFSET.0,
                &width,
            )
            && let Some(style) = &span.component_style
            && let Some(event) = &style.click_event
        {
            match event {
                ClickEvent::ChangePage(target) => {
                    let target = target - 1;
                    if target != i32::from(menu_page) {
                        button = u32::try_from(BUTTON_PAGE_JUMP_RANGE_START + target).ok();
                    }
                }
                other => click_event = Some(other.clone()),
            }
        }
    }

    let controls_top = top + IMAGE_HEIGHT + 2.0;
    let mut click_sound = false;
    let label = |key: &'static str, fallback| crate::lang::translate(key).unwrap_or(fallback);
    let mut menu_button = |elements: &mut Vec<MenuElement>, x: f32, w: f32, text: &str| {
        let clicked = push_button(
            elements,
            cursor,
            x * gs,
            controls_top * gs,
            w * gs,
            BUTTON_HEIGHT * gs,
            gs,
            FONT_SIZE * gs,
            text,
            true,
        ) && input.left_pressed;
        click_sound |= clicked;
        clicked
    };
    let middle = (gui_half_width(screen_w, gs) / gs).floor();
    let done_label = label("gui.done", "Done");
    let (done, take) = if may_build {
        let done_x = middle - MENU_BUTTON_WIDTH - MENU_BUTTON_MARGIN / 2.0;
        let done = menu_button(elements, done_x, MENU_BUTTON_WIDTH, done_label);
        let take = menu_button(
            elements,
            middle + MENU_BUTTON_MARGIN / 2.0,
            MENU_BUTTON_WIDTH,
            label("lectern.take_book", "Take Book"),
        );
        (done, take)
    } else {
        let done_x = ((gui_width - 200.0) / 2.0).trunc();
        (menu_button(elements, done_x, 200.0, done_label), false)
    };
    if take {
        button = Some(BUTTON_TAKE_BOOK);
    }

    LecternFrame {
        container: ContainerResult {
            clicked_outside: done,
            ops: Vec::new(),
            button,
            hovered: None,
            pointer,
        },
        click_sound,
        click_event,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::text::span_text;

    fn width(spans: &[TextSpan]) -> f32 {
        span_text(spans).chars().count() as f32 * 6.0
    }

    #[test]
    fn a_page_breaks_at_each_newline_and_wraps_to_the_text_width() {
        let page = [TextSpan::new("one\n\ntwo".into(), PAGE_TEXT_COLOR)];
        let lines = split_page(&page, &width);
        let text: Vec<_> = lines.iter().map(|line| span_text(line)).collect();
        assert_eq!(text, ["one", "", "two"]);

        let long = [TextSpan::new("word ".repeat(10), PAGE_TEXT_COLOR)];
        assert!(split_page(&long, &width).len() > 1);
    }

    #[test]
    fn a_click_lands_on_the_span_under_it() {
        let line = [
            TextSpan::new("ab".into(), PAGE_TEXT_COLOR),
            TextSpan::new("cd".into(), PAGE_TEXT_COLOR),
        ];
        assert_eq!(
            span_at(&line, 5.0, &width).map(|s| s.text.as_str()),
            Some("ab")
        );
        assert_eq!(
            span_at(&line, 13.0, &width).map(|s| s.text.as_str()),
            Some("cd")
        );
        assert!(span_at(&line, 30.0, &width).is_none());
    }
}
