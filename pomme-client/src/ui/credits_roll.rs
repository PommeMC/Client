//! Vanilla `WinScreen`'s scrolling roll, shared by the main menu's credits
//! (`poem = false`) and the end of the game (`poem = true`).

use serde::Deserialize;

use crate::renderer::pipelines::menu_overlay::MenuElement;
use crate::ui::common::{self, WHITE};
use crate::ui::menu::{CREDITS_KEY_CTRL_L, CREDITS_KEY_CTRL_R, CREDITS_KEY_SPACE, CREDITS_KEY_UP};
use crate::ui::text::TextSpan;

/// `WinScreen`'s line pitch.
const LINE_H: f32 = 12.0;
const SPEEDUP_FACTOR: f32 = 5.0;
const SPEEDUP_FACTOR_FAST: f32 = 15.0;
const CREDITS_KEY_CTRL: u8 = CREDITS_KEY_CTRL_L | CREDITS_KEY_CTRL_R;
/// `WinScreen.NAME_PREFIX`: names indent under their title.
const NAME_PREFIX: &str = "           ";
const SECTION_HEADING: &str = "============";
/// `WinScreen.OBFUSCATE_TOKEN`: `§f§k§a§b`, which the poem files mark the
/// garbled words with.
const OBFUSCATE_TOKEN: &str = "\u{a7}f\u{a7}k\u{a7}a\u{a7}b";
/// The `RandomSource` seed `addPoemFile` garbles them with.
const POEM_SEED: i64 = 8_124_371;

const YELLOW: [f32; 4] = common::rgb(0xFFFF55);
const GRAY: [f32; 4] = common::rgb(0xAAAAAA);

#[derive(Deserialize)]
struct Section {
    section: String,
    disciplines: Vec<Discipline>,
}

#[derive(Deserialize)]
struct Discipline {
    discipline: String,
    titles: Vec<Title>,
}

#[derive(Deserialize)]
struct Title {
    title: String,
    names: Vec<String>,
}

/// One line of the roll.
pub(crate) struct RollLine {
    pub spans: Vec<TextSpan>,
    pub centered: bool,
}

impl RollLine {
    fn plain(text: impl Into<String>, centered: bool, color: [f32; 4]) -> Self {
        Self {
            spans: vec![TextSpan::new(text.into(), color)],
            centered,
        }
    }

    /// `addEmptyLine`.
    fn blank() -> Self {
        Self {
            spans: Vec::new(),
            centered: false,
        }
    }
}

/// Vanilla ends every heading and title block with two `addEmptyLine()` calls.
fn push_gap(lines: &mut Vec<RollLine>) {
    lines.extend([RollLine::blank(), RollLine::blank()]);
}

/// `WinScreen.addCreditsFile`: sections expand to heading/name/heading, then
/// each discipline's titles with their indented names. Pomme's own credits
/// leave their first section unnamed, which skips its heading.
pub(crate) fn credits_lines(json: &str) -> Vec<RollLine> {
    let sections: Vec<Section> = match serde_json::from_str(json) {
        Ok(sections) => sections,
        Err(error) => {
            tracing::error!("Couldn't load credits: {error}");
            return Vec::new();
        }
    };
    let mut lines = Vec::new();
    for section in &sections {
        if !section.section.is_empty() {
            lines.push(RollLine::plain(SECTION_HEADING, true, WHITE));
            lines.push(RollLine::plain(&section.section, true, YELLOW));
            lines.push(RollLine::plain(SECTION_HEADING, true, WHITE));
            push_gap(&mut lines);
        }
        for discipline in &section.disciplines {
            if !discipline.discipline.is_empty() {
                lines.push(RollLine::plain(&discipline.discipline, true, YELLOW));
                push_gap(&mut lines);
            }
            for title in &discipline.titles {
                lines.push(RollLine::plain(&title.title, false, GRAY));
                for name in &title.names {
                    lines.push(RollLine::plain(
                        format!("{NAME_PREFIX}{name}"),
                        false,
                        WHITE,
                    ));
                }
                push_gap(&mut lines);
            }
        }
    }
    lines
}

/// `RandomSource.createThreadLocalInstance`: Java's 48-bit LCG.
struct PoemRandom(u64);

impl PoemRandom {
    fn new(seed: i64) -> Self {
        Self((seed as u64 ^ 0x5_DEEC_E66D) & 0xFFFF_FFFF_FFFF)
    }

    /// `next(31)`.
    fn next31(&mut self) -> u32 {
        self.0 = (self.0.wrapping_mul(0x5_DEEC_E66D).wrapping_add(11)) & 0xFFFF_FFFF_FFFF;
        (self.0 >> 17) as u32
    }

    /// `BitRandomSource.nextInt(bound)`.
    fn next_int(&mut self, bound: u32) -> u32 {
        if bound.is_power_of_two() {
            return ((u64::from(bound) * u64::from(self.next31())) >> 31) as u32;
        }
        loop {
            let sample = self.next31();
            let value = sample % bound;
            if sample - value + (bound - 1) < 1 << 31 {
                return value;
            }
        }
    }
}

/// `WinScreen.addPoemFile` for one file's lines: `PLAYERNAME` becomes
/// `player`, each obfuscation token a garbled run of three to six, and every
/// line, wrapped to 256 by `wrap`, is followed by an empty one; eight more
/// close the file. Each file garbles from a fresh seed.
fn poem_lines(
    text: &str,
    player: &str,
    wrap: &dyn Fn(&[TextSpan]) -> Vec<Vec<TextSpan>>,
    lines: &mut Vec<RollLine>,
) {
    let mut rng = PoemRandom::new(POEM_SEED);
    for line in crate::ui::menu::java_lines(text) {
        let mut line = line.replace("PLAYERNAME", player);
        while let Some(pos) = line.find(OBFUSCATE_TOKEN) {
            let garbled = &"XXXXXXXX"[..rng.next_int(4) as usize + 3];
            line = format!(
                "{}\u{a7}f\u{a7}k{garbled}{}",
                &line[..pos],
                &line[pos + OBFUSCATE_TOKEN.len()..]
            );
        }
        // `StringSplitter.splitLines` gives an empty line none.
        if !line.is_empty() {
            let spans = crate::ui::text::legacy_format_spans(&[TextSpan::new(line, WHITE)], true);
            lines.extend(wrap(&spans).into_iter().map(|spans| RollLine {
                spans,
                centered: false,
            }));
        }
        lines.push(RollLine::blank());
    }
    lines.extend(std::iter::repeat_with(RollLine::blank).take(8));
}

/// `WinScreen.init` with `poem = true`: the end poem, the credits, then the
/// post-credits text.
pub(crate) fn poem_roll(
    end_poem: &str,
    credits_json: &str,
    post_credits: &str,
    player: &str,
    wrap: &dyn Fn(&[TextSpan]) -> Vec<Vec<TextSpan>>,
) -> Vec<RollLine> {
    let mut lines = Vec::new();
    poem_lines(end_poem, player, wrap, &mut lines);
    lines.extend(credits_lines(credits_json));
    poem_lines(post_credits, player, wrap, &mut lines);
    lines
}

/// `WinScreen` latches its key state from `keyPressed` / `keyReleased`, which
/// OS key repeats also reach. So a key held from before the roll opened starts
/// counting only once its repeat arrives, and any release clears it.
fn latch_keys(state: &mut u8, down: u8, pressed: u8) -> u8 {
    *state = (*state | pressed) & down;
    *state
}

/// `WinScreen.calculateScrollSpeed`, without its direction term; the control
/// keys count only while Space is down.
fn scroll_speed(unmodified: f32, keys: u8) -> f32 {
    if keys & CREDITS_KEY_SPACE == 0 {
        return unmodified;
    }
    let modifiers = (keys & CREDITS_KEY_CTRL).count_ones() as f32;
    unmodified * (SPEEDUP_FACTOR + modifiers * SPEEDUP_FACTOR_FAST)
}

/// `WinScreen` skips anything scrolled past the top or not yet risen into view.
pub(crate) fn visible(top: f32, h: f32, sh: f32) -> bool {
    top + h > 0.0 && top < sh
}

/// A roll's scroll position and held keys.
pub(crate) struct CreditsRoll {
    /// `WinScreen.scroll`, in GUI units.
    pub scroll: f32,
    keys: u8,
    /// `unmodifiedScrollSpeed`: 0.75, or 0.5 under the poem.
    unmodified_speed: f32,
    /// Where scrolling back stops.
    floor: f32,
}

impl CreditsRoll {
    /// A fresh `WinScreen`: nothing held, starting at `floor`.
    pub fn new(poem: bool, floor: f32) -> Self {
        Self {
            scroll: floor,
            keys: 0,
            unmodified_speed: if poem { 0.5 } else { 0.75 },
            floor,
        }
    }

    /// Scrolls by `dt` seconds: Up reverses it, Space and Control speed it
    /// up. Vanilla advances by partial ticks, so the delta scales by 20 tps.
    pub fn advance(&mut self, dt: f32, keys_down: u8, keys_pressed: u8) {
        let keys = latch_keys(&mut self.keys, keys_down, keys_pressed);
        let direction = if keys & CREDITS_KEY_UP != 0 {
            -1.0
        } else {
            1.0
        };
        let step = dt * 20.0 * scroll_speed(self.unmodified_speed, keys) * direction;
        self.scroll = (self.scroll + step).max(self.floor);
    }

    /// `WinScreen.tick`'s end: the last line has passed, with the screen's
    /// height twice over and 24 to spare.
    pub fn finished(&self, line_count: usize, sh_units: f32) -> bool {
        self.scroll > line_count as f32 * LINE_H + 2.0 * sh_units + 24.0
    }

    /// The lines from `first_line_y` (screen pixels, unscrolled), centred on
    /// `cx` or laid from `left_x`. Vanilla parks only the final line at
    /// mid-screen, and still culls it on its unparked position, so it leaves
    /// once that scrolls out.
    #[allow(clippy::too_many_arguments)]
    pub fn push_lines(
        &self,
        elements: &mut Vec<MenuElement>,
        lines: &[RollLine],
        first_line_y: f32,
        cx: f32,
        left_x: f32,
        gs: f32,
        sh: f32,
    ) {
        let y_offs = -self.scroll * gs;
        for (i, line) in lines.iter().enumerate() {
            let y = first_line_y + i as f32 * LINE_H * gs + y_offs;
            let draw_y = if i == lines.len() - 1 {
                y - (y - (sh / 2.0 - LINE_H / 2.0 * gs)).min(0.0)
            } else {
                y
            };
            if line.spans.is_empty() || !visible(y, (LINE_H + 8.0) * gs, sh) {
                continue;
            }
            elements.push(MenuElement::McText {
                x: if line.centered { cx } else { left_x },
                y: draw_y,
                spans: line.spans.clone(),
                scale: common::FONT_SIZE * gs,
                centered: line.centered,
                shadow: true,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CREDITS: &str = r#"[{"section": "Mojang", "disciplines": [
        {"discipline": "", "titles": [{"title": "Creator", "names": ["Someone"]}]}
    ]}]"#;

    #[test]
    fn credits_parse_into_vanilla_shaped_lines() {
        let lines = credits_lines(CREDITS);
        let text = |i: usize| crate::ui::text::span_text(&lines[i].spans);
        assert_eq!(text(0), SECTION_HEADING);
        assert_eq!(text(1), "Mojang");
        assert!(lines[1].centered);
        assert_eq!(lines[1].spans[0].color, YELLOW);
        assert_eq!(text(2), SECTION_HEADING);
        // The empty discipline adds no line; the title is left-aligned gray.
        assert_eq!(text(5), "Creator");
        assert!(!lines[5].centered);
        assert_eq!(text(6), format!("{NAME_PREFIX}Someone"));
    }

    /// `addPoemFile`: the player's name goes in, each token becomes a run
    /// of three to six garbled X's, and every line is followed by a blank.
    #[test]
    fn poem_lines_fill_the_name_and_garble_the_tokens() {
        let mut lines = Vec::new();
        let wrap = |spans: &[TextSpan]| vec![spans.to_vec()];
        let text = format!("Hello PLAYERNAME\n\n{OBFUSCATE_TOKEN}friend");
        poem_lines(&text, "Steve", &wrap, &mut lines);
        // The empty line between adds only its blank.
        assert_eq!(lines.len(), 5 + 8);
        assert_eq!(crate::ui::text::span_text(&lines[0].spans), "Hello Steve");
        assert!(lines[1].spans.is_empty());
        assert!(lines[2].spans.is_empty());
        let garbled = crate::ui::text::span_text(&lines[3].spans);
        let xs = garbled.trim_end_matches("friend");
        assert!((3..=6).contains(&xs.len()) && xs.chars().all(|c| c == 'X'));
        assert!(lines[3].spans[0].obfuscated);
    }

    /// Each file starts its garbling over, as `addPoemFile` seeds its own
    /// random.
    #[test]
    fn each_poem_file_garbles_from_the_same_seed() {
        let wrap = |spans: &[TextSpan]| vec![spans.to_vec()];
        let file = OBFUSCATE_TOKEN;
        let lines = poem_roll(file, "[]", file, "Steve", &wrap);
        let text = |i: usize| crate::ui::text::span_text(&lines[i].spans);
        assert_eq!(text(0), text(lines.len() - 10));
    }

    /// Java's `Random(8124371)` draws these from `nextInt(4)`.
    #[test]
    fn poem_random_matches_java() {
        let mut rng = PoemRandom::new(POEM_SEED);
        let draws: Vec<u32> = (0..8).map(|_| rng.next_int(4)).collect();
        assert_eq!(draws, [3, 3, 2, 0, 2, 3, 0, 3]);
    }

    #[test]
    fn held_key_counts_only_from_its_next_press() {
        // Space activated the button on the previous screen, so the roll opens
        // with it down but unpressed; only its repeat starts the speed-up.
        let mut state = 0;
        assert_eq!(latch_keys(&mut state, CREDITS_KEY_SPACE, 0), 0);
        assert_eq!(
            latch_keys(&mut state, CREDITS_KEY_SPACE, CREDITS_KEY_SPACE),
            CREDITS_KEY_SPACE
        );
        assert_eq!(
            latch_keys(&mut state, CREDITS_KEY_SPACE, 0),
            CREDITS_KEY_SPACE
        );
        assert_eq!(latch_keys(&mut state, 0, 0), 0);
    }

    #[test]
    fn scroll_speed_matches_calculate_scroll_speed() {
        // `speedupModifiers` is only consulted while `speedupActive`.
        assert_eq!(scroll_speed(0.75, 0), 0.75);
        assert_eq!(scroll_speed(0.75, CREDITS_KEY_UP | CREDITS_KEY_CTRL), 0.75);
        assert_eq!(scroll_speed(0.75, CREDITS_KEY_SPACE), 3.75);
        assert_eq!(
            scroll_speed(0.75, CREDITS_KEY_SPACE | CREDITS_KEY_CTRL_L),
            15.0
        );
        assert_eq!(
            scroll_speed(0.75, CREDITS_KEY_SPACE | CREDITS_KEY_CTRL),
            26.25
        );
        assert_eq!(scroll_speed(0.5, CREDITS_KEY_SPACE), 2.5);
    }
}
