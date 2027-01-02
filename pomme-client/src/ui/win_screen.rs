//! Vanilla `WinScreen` with `poem = true`, which `ClientPacketListener` opens
//! on `WIN_GAME`: the end poem, the credits and the post-credits text rolling
//! over the end portal, then `PERFORM_RESPAWN`.
// TODO: `Musics.CREDITS` (pomme plays no music in game).

use crate::renderer::pipelines::menu_overlay::{MenuElement, SpriteId};
use crate::resources::{ResourceId, ResourceManager, resource_id};
use crate::ui::common;
use crate::ui::credits_roll::{self, CreditsRoll, RollLine};
use crate::ui::text::TextSpan;

const END_POEM: ResourceId = resource_id!("minecraft:texts/end.txt");
const CREDITS: ResourceId = resource_id!("minecraft:texts/credits.json");
const POST_CREDITS: ResourceId = resource_id!("minecraft:texts/postcredits.txt");
/// `Font.split`'s width for the poem lines.
const POEM_WIDTH: f32 = 256.0;

/// `WinScreen.init`'s files and the player's name, read when it opens and
/// laid out on its first frame, which has the font.
struct Texts {
    end_poem: String,
    credits: String,
    post_credits: String,
    player: String,
}

pub struct WinScreen {
    roll: CreditsRoll,
    texts: Option<Texts>,
    lines: Vec<RollLine>,
    /// `onClose`: Escape ends it early.
    closed: bool,
}

/// `WinScreen.wrapCreditsIO`: a file that can't be read logs and adds
/// nothing.
fn read_text(resources: &dyn ResourceManager, id: &ResourceId) -> String {
    let bytes = resources.get_resource(id).and_then(|resource| {
        resource
            .map(|resource| resource.content().read_all().map_err(std::io::Error::from))
            .transpose()
    });
    match bytes {
        Ok(bytes) => String::from_utf8_lossy(&bytes.unwrap_or_default()).into_owned(),
        Err(error) => {
            tracing::error!("Couldn't load credits from file {id}: {error}");
            String::new()
        }
    }
}

impl WinScreen {
    pub fn new(resources: &dyn ResourceManager, player: &str) -> Self {
        Self {
            roll: CreditsRoll::new(true, 0.0),
            texts: Some(Texts {
                end_poem: read_text(resources, &END_POEM),
                credits: read_text(resources, &CREDITS),
                post_credits: read_text(resources, &POST_CREDITS),
                player: player.to_owned(),
            }),
            lines: Vec::new(),
            closed: false,
        }
    }

    /// `WinScreen.onClose`, which respawns as the roll's end does.
    pub fn close(&mut self) {
        self.closed = true;
    }

    /// Draws the frame `dt` seconds on, the poem wrapped by `width0` (GUI
    /// units at scale 1). True once it's closed or the roll has passed, when
    /// vanilla's `tick` respawns.
    #[allow(clippy::too_many_arguments)]
    pub fn build(
        &mut self,
        elements: &mut Vec<MenuElement>,
        sw: f32,
        sh: f32,
        gs: f32,
        dt: f32,
        keys_down: u8,
        keys_pressed: u8,
        width0: &dyn Fn(&[TextSpan]) -> f32,
    ) -> bool {
        if self.closed {
            return true;
        }
        if let Some(texts) = self.texts.take() {
            let wrap = |spans: &[TextSpan]| crate::ui::chat::wrap_spans(spans, POEM_WIDTH, width0);
            self.lines = credits_roll::poem_roll(
                &texts.end_poem,
                &texts.credits,
                &texts.post_credits,
                &texts.player,
                &wrap,
            );
        }
        self.roll.advance(dt, keys_down, keys_pressed);
        let height = (sh / gs).floor();
        if self.roll.finished(self.lines.len(), height) {
            return true;
        }
        elements.push(MenuElement::EndPortalBackground);
        elements.push(MenuElement::CreditsVignette { w: sw, h: sh });
        // `extractRenderState`: the logo 50 below the screen, the lines 100
        // under it, all scrolled up.
        let cx = common::gui_half_width(sw, gs);
        let logo_y = (height + 50.0) * gs;
        common::push_minecraft_logo(
            elements,
            cx,
            logo_y - self.roll.scroll * gs,
            gs,
            SpriteId::JavaEdition,
        );
        self.roll.push_lines(
            elements,
            &self.lines,
            logo_y + 100.0 * gs,
            cx,
            cx - 128.0 * gs,
            gs,
            sh,
        );
        false
    }
}
