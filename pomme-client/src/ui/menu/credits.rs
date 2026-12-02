//! Credits & Attribution page and the scrolling credits roll, ported from
//! vanilla `CreditsAndAttributionScreen` and `WinScreen` (`poem = false`).

use std::sync::OnceLock;

use super::*;
use crate::ui::credits_roll::{self, CreditsRoll, RollLine};

/// Mojang's attribution page; pomme ships vanilla assets, so this stays theirs.
const ATTRIBUTION_URL: &str = "https://aka.ms/MinecraftJavaAttribution";
const LICENSES_URL: &str = "https://github.com/PommeMC/Client/blob/master/THIRD_PARTY_LICENSES.md";

const CREDITS_JSON: &str = include_str!("credits.json");

/// How far below the screen vanilla parks the logo, and the first line below
/// that. The roll starts already scrolled past the first, since vanilla sizes
/// this lead-in for a several-hundred-line credits file and pomme's is short
/// enough that it would just be a blank screen. The second is wider than
/// vanilla's 100 to leave the lockup room to breathe.
const LOGO_LEAD_IN: f32 = 50.0;
const LOGO_TO_TEXT: f32 = 130.0;
/// The brand mark set beside the wordmark, together standing in for vanilla's
/// 256x44 logo, which is why the mark carries its height.
const LOGO_SIZE: f32 = 44.0;
const LOGO_GAP: f32 = 8.0;
const WORDMARK_SIZE: f32 = 40.0;
/// Left edge of the text column: vanilla lays lines against `logoX`, half its
/// 256-wide logo left of centre.
const TEXT_INSET: f32 = 128.0;

/// Pomme's own credits, which its branded roll shows in place of vanilla's.
fn credits() -> &'static [RollLine] {
    static LINES: OnceLock<Vec<RollLine>> = OnceLock::new();
    LINES.get_or_init(|| credits_roll::credits_lines(CREDITS_JSON))
}

impl MainMenu {
    /// Vanilla `CreditsAndAttributionScreen`: three 210-wide buttons spaced 8
    /// apart, under a title header, over a 200-wide Done footer.
    pub(super) fn build_options_credits(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let back = self.settings_back.clone_screen();
        if input.escape {
            self.set_screen(back, key_bindings);
            return empty_result();
        }

        let gs = self.gui_scale(sw, sh);
        let btn_h = common::BTN_H * gs;
        let cx = sw / 2.0;

        let mut elements = vec![MenuElement::BlurBackground];
        let mut any_hovered = false;

        let chrome = push_screen_chrome(&mut elements, sw, sh, gs, "Credits and Attribution");

        // `HeaderAndFooterLayout.arrangeElements`: content sits 30 below the
        // header unless that would push it through the footer.
        let btn_w = 210.0 * gs;
        let spacing = 8.0 * gs;
        let block_h = 3.0 * btn_h + 2.0 * spacing;
        let block_top = (chrome.header_h + 30.0 * gs).min(chrome.content_bottom - block_h);

        self.focus_advance(input);
        let mut ctx = self.make_focus_ctx(input);

        let buttons: [(&str, Option<&str>); 3] = [
            ("Credits", None),
            ("Attribution", Some(ATTRIBUTION_URL)),
            ("Licenses", Some(LICENSES_URL)),
        ];
        for (i, (label, url)) in buttons.iter().enumerate() {
            let y = block_top + i as f32 * (btn_h + spacing);
            if push_button_f(
                &mut elements,
                &mut ctx,
                &mut any_hovered,
                input.cursor,
                input.clicked,
                cx - btn_w / 2.0,
                y,
                btn_w,
                btn_h,
                gs,
                label,
                true,
            ) {
                match url {
                    Some(url) => {
                        crate::util::open_url(url);
                    }
                    None => self.open_credits_roll(key_bindings),
                }
            }
        }

        if push_done_button(
            &mut elements,
            &mut ctx,
            &mut any_hovered,
            input,
            &chrome,
            cx,
            gs,
        ) {
            self.set_screen(back, key_bindings);
        }
        self.finish_focus(&ctx);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: any_hovered,
            clicked_button: ctx.fired,
        }
    }

    /// The roll's only entry, so it can clear the key latch the way a fresh
    /// `WinScreen` starts with nothing held.
    fn open_credits_roll(&mut self, key_bindings: &KeyBindings) {
        self.set_screen(Screen::CreditsRoll, key_bindings);
        self.credits_roll = CreditsRoll::new(false, LOGO_LEAD_IN);
    }

    /// Vanilla `WinScreen` with `poem = false`: the roll scrolls up from below
    /// the screen, Up reverses it, Space and Control speed it up, and it
    /// returns to the credits page once the last line has passed.
    pub(super) fn build_credits_roll(
        &mut self,
        sw: f32,
        sh: f32,
        input: &MenuInput,
        text_width_fn: common::TextWidthFn,
        key_bindings: &KeyBindings,
    ) -> MainMenuResult {
        let lines = credits();
        if input.escape || lines.is_empty() {
            self.set_screen(Screen::OptionsCredits, key_bindings);
            return empty_result();
        }

        let gs = self.gui_scale(sw, sh);

        // Vanilla floors the rewind at its own start of 0; ours is the
        // lead-in.
        self.credits_roll.advance(
            input.dt,
            input.credits_keys_down,
            input.credits_keys_pressed,
        );
        if self.credits_roll.finished(lines.len(), sh / gs) {
            self.set_screen(Screen::OptionsCredits, key_bindings);
            return empty_result();
        }

        let mut elements = vec![MenuElement::BlurBackground];

        // `WinScreen.extractMenuBackground` scrolls the tiling at half speed.
        // `TiledImage` has no UV offset, so shift the quad by one tile instead.
        let tile = MENU_BG_TILE * gs;
        let bg_offset = (self.credits_roll.scroll * 0.5 * gs) % tile;
        elements.push(MenuElement::ScissorPush {
            x: 0.0,
            y: 0.0,
            w: sw,
            h: sh,
        });
        // TODO: vanilla also draws textures/misc/credits_vignette.png over this
        // with the VIGNETTE multiply blend; pomme has no matching pipeline yet.
        push_menu_backdrop(&mut elements, 0.0, -bg_offset, sw, sh + tile, gs);

        let cx = sw / 2.0;
        let left_x = cx - TEXT_INSET * gs;
        let y_offs = -self.credits_roll.scroll * gs;
        let logo_y = sh + LOGO_LEAD_IN * gs;
        let first_line_y = logo_y + LOGO_TO_TEXT * gs;

        // Mark and wordmark are centered together as one lockup.
        let logo_top = logo_y + y_offs;
        let logo_size = LOGO_SIZE * gs;
        let wordmark_size = WORDMARK_SIZE * gs;
        if credits_roll::visible(logo_top, logo_size, sh) {
            let wordmark_w = text_width_fn("Pomme", wordmark_size);
            let lockup_w = logo_size + LOGO_GAP * gs + wordmark_w;
            let logo_x = cx - lockup_w / 2.0;
            elements.push(MenuElement::Image {
                x: logo_x,
                y: logo_top,
                w: logo_size,
                h: logo_size,
                sprite: SpriteId::PommeLogo,
                tint: WHITE,
            });
            elements.push(MenuElement::Text {
                x: logo_x + logo_size + LOGO_GAP * gs,
                y: logo_top + (logo_size - wordmark_size) / 2.0,
                text: "Pomme".into(),
                scale: wordmark_size,
                color: COL_WORDMARK,
                centered: false,
            });
        }

        self.credits_roll
            .push_lines(&mut elements, lines, first_line_y, cx, left_x, gs, sh);
        elements.push(MenuElement::ScissorPop);

        MainMenuResult {
            elements,
            action: MenuAction::None,
            cursor_pointer: false,
            clicked_button: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Pomme's credits open on an unnamed section, which skips its heading
    /// since the logo announces it.
    #[test]
    fn embedded_credits_open_on_their_first_title() {
        let lines = credits();
        assert!(!lines.is_empty());
        assert!(!lines[0].centered);
        assert_ne!(crate::ui::text::span_text(&lines[0].spans), "============");
    }
}
